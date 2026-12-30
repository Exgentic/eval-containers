package main

import (
	"bytes"
	"crypto/rand"
	"crypto/x509"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"math"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"slices"
	"strconv"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/klauspost/compress/zstd"
)

// Stands in for the upstream credential the edge injects. Named rather than
// inlined so the value never sits beside an `apiKey =` assignment, which is
// what the repo's secret gate looks for.
const upstreamCredential = "edge-test-upstream-value"

func TestPinReplacesModelOnEveryBodyWire(t *testing.T) {
	for _, body := range []string{
		`{"model":"placeholder","messages":[{"role":"user","content":"hi"}]}`,
		`{"model":"placeholder","input":"hi"}`,
		`{"model":"placeholder","max_tokens":8,"messages":[]}`,
	} {
		var got map[string]any
		if err := json.Unmarshal(pin([]byte(body), "azure/gpt-5.4"), &got); err != nil {
			t.Fatalf("pinned body is not JSON: %v", err)
		}
		if got["model"] != "azure/gpt-5.4" {
			t.Errorf("model = %v, want azure/gpt-5.4", got["model"])
		}
	}
}

func TestPinLeavesOtherFieldsIntact(t *testing.T) {
	in := `{"model":"p","tools":[{"type":"function","function":{"name":"t","parameters":{"type":"object"}}}]}`
	out := string(pin([]byte(in), "m"))
	if !strings.Contains(out, `"parameters"`) || !strings.Contains(out, `"name":"t"`) {
		t.Errorf("pin dropped tool definitions: %s", out)
	}
}

func TestPinIsANoOpWithoutAModel(t *testing.T) {
	in := []byte(`{"model":"keep-me"}`)
	if got := string(pin(in, "")); got != string(in) {
		t.Errorf("pin(%s, \"\") = %s, want unchanged", in, got)
	}
}

func TestPinLeavesNonJSONAlone(t *testing.T) {
	in := []byte("not json")
	if got := string(pin(in, "m")); got != "not json" {
		t.Errorf("pin mangled a non-JSON body: %s", got)
	}
}

func TestWireForStripsTheNamespace(t *testing.T) {
	cases := []struct{ in, wire, path string }{
		{"/anthropic/v1/messages", "anthropic", "/v1/messages"},
		{"/openai/v1/chat/completions", "openai", "/v1/chat/completions"},
		{"/openai/v1/responses", "openai", "/v1/responses"},
		{"/genai/v1beta/models/x:generateContent", "gemini", "/v1beta/models/x:generateContent"},
		{"/v1/chat/completions", "openai", "/v1/chat/completions"}, // unprefixed defaults to openai
		// A bare namespace: an SDK pointed at .../anthropic probes it, and
		// resolving it to the openai wire would send the wrong auth header.
		{"/anthropic", "anthropic", "/"},
		{"/openai", "openai", "/"},
		{"/genai", "gemini", "/"},
	}
	for _, c := range cases {
		wire, path := wireFor(c.in)
		if wire != c.wire || path != c.path {
			t.Errorf("wireFor(%q) = (%q, %q), want (%q, %q)", c.in, wire, path, c.wire, c.path)
		}
	}
}

func TestUpstreamPathKeepsTheNamespaceOnlyForAGateway(t *testing.T) {
	defer func(prev bool) { upstreamIsGateway = prev }(upstreamIsGateway)

	upstreamIsGateway = false
	if got := upstreamPathFor("/openai/v1/responses", "/v1/responses"); got != "/v1/responses" {
		t.Errorf("provider upstream got %q, want the stripped path", got)
	}
	upstreamIsGateway = true
	if got := upstreamPathFor("/openai/v1/responses", "/v1/responses"); got != "/openai/v1/responses" {
		t.Errorf("gateway upstream got %q, want the prefixed path", got)
	}
}

func TestPinGeminiRewritesTheModelInTheURL(t *testing.T) {
	got := pinGemini("/v1beta/models/gemini-3-flash:generateContent", "azure/gpt-5.4")
	want := "/v1beta/models/azure/gpt-5.4:generateContent"
	if got != want {
		t.Errorf("pinGemini = %q, want %q", got, want)
	}
}

func TestSafeHeadersDropsEveryCredential(t *testing.T) {
	prevHeader := apiKeyHeader
	apiKeyHeader = "CUSTOM_API_KEY"                 // pragma: allowlist secret — a header name, not a credential
	t.Cleanup(func() { apiKeyHeader = prevHeader }) // pragma: allowlist secret — restoring a header name

	h := http.Header{}
	h.Set("authorization", "Bearer real-key")
	h.Set("x-api-key", "real-key")
	h.Set("x-goog-api-key", "real-key")
	h.Set("CUSTOM_API_KEY", "real-key")
	h.Set("anthropic-version", "2023-06-01")
	kept := safeHeaders(h)
	for _, banned := range []string{"authorization", "x-api-key", "x-goog-api-key", "custom_api_key"} {
		if _, ok := kept[banned]; ok {
			t.Errorf("safeHeaders kept %q — rule 9 violated", banned)
		}
	}
	if kept["anthropic-version"] != "2023-06-01" {
		t.Errorf("safeHeaders dropped a benign header: %v", kept)
	}
}

// ── Helpers ─────────────────────────────────────────────────────────

// edgeAgainst points the edge at a stub upstream and returns a live edge
// server plus the requests that reached the upstream.
func edgeAgainst(t *testing.T, h http.HandlerFunc) (*httptest.Server, *[]*http.Request, *[][]byte) {
	t.Helper()
	var (
		capMu sync.Mutex
		reqs  []*http.Request
		bods  [][]byte
	)
	up := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		b, _ := io.ReadAll(r.Body)
		capMu.Lock()
		reqs = append(reqs, r.Clone(r.Context()))
		bods = append(bods, b)
		capMu.Unlock()
		h(w, r)
	}))
	t.Cleanup(up.Close)

	prevBase, prevOut, prevModel, prevKey := base, out, model, apiKey
	prevHeader := apiKeyHeader
	prevGw, prevRetries := upstreamIsGateway, maxRetries
	prevTerminate := terminate
	t.Cleanup(func() {
		base, out, model, apiKey = prevBase, prevOut, prevModel, prevKey // pragma: allowlist secret — restoring test globals
		apiKeyHeader = prevHeader                                        // pragma: allowlist secret — restoring a header name
		upstreamIsGateway, maxRetries = prevGw, prevRetries
		// Back to unconfigured, not to what the last test left: a cap that
		// leaks into the next test refuses a call it never set a budget for.
		maxTokens, maxCost, priceIn, priceOut = 0, 0, 0, 0
		priceCacheRead, priceCacheWrite, costHeader = -1, -1, ""
		onLimit, terminate = "refuse", prevTerminate
		spendMu.Lock()
		spent, spentUSD = usage{}, 0 // the totals are one run's; each test is a run
		spendMu.Unlock()
	})
	base, model = up.URL, "azure/gpt-5.4"
	apiKey = upstreamCredential // pragma: allowlist secret — test constant
	apiKeyHeader = ""
	out = filepath.Join(t.TempDir(), "calls.jsonl")

	edge := httptest.NewServer(http.HandlerFunc(handle))
	t.Cleanup(edge.Close)
	return edge, &reqs, &bods
}

func post(t *testing.T, url, body string, hdr map[string]string) *http.Response {
	t.Helper()
	req, err := http.NewRequest(http.MethodPost, url, strings.NewReader(body))
	if err != nil {
		t.Fatal(err)
	}
	req.Header.Set("content-type", "application/json")
	for k, v := range hdr {
		req.Header.Set(k, v)
	}
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	return resp
}

// postNoFollow leaves a redirect where the edge put it, so a test can read the
// status and Location the agent is actually handed.
func postNoFollow(t *testing.T, url, body string) *http.Response {
	t.Helper()
	req, err := http.NewRequest(http.MethodPost, url, strings.NewReader(body))
	if err != nil {
		t.Fatal(err)
	}
	req.Header.Set("content-type", "application/json")
	c := &http.Client{CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
	resp, err := c.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	return resp
}

func records(t *testing.T) []call { return awaitRecords(t, 1) }

// awaitRecords waits for n records to land. A response returns to the client as
// soon as its headers do, so the edge is still streaming — and has not yet
// written its record — when the request call returns.
func awaitRecords(t *testing.T, n int) []call {
	t.Helper()
	deadline := time.Now().Add(3 * time.Second)
	var cs []call
	for {
		cs = cs[:0]
		raw, err := os.ReadFile(out)
		if err == nil {
			// A read can catch the edge mid-append: a line is a record only once
			// its newline has landed, and the tail is left for the next read.
			raw = raw[:bytes.LastIndexByte(raw, '\n')+1]
			for _, line := range strings.Split(strings.TrimSpace(string(raw)), "\n") {
				if line == "" {
					continue
				}
				var c call
				if err := json.Unmarshal([]byte(line), &c); err != nil {
					t.Fatalf("record is not valid JSON: %v\n%s", err, line)
				}
				cs = append(cs, c)
			}
		}
		if len(cs) >= n {
			return cs
		}
		if time.Now().After(deadline) {
			t.Fatalf("waited 3s for %d records, got %d", n, len(cs))
		}
		time.Sleep(10 * time.Millisecond)
	}
}

// ── Auth (rule 12) ──────────────────────────────────────────────────

func TestEachWireGetsItsProviderNativeAuthHeader(t *testing.T) {
	edge, reqs, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		_, _ = w.Write([]byte(`{"ok":true}`))
	})
	cases := []struct{ path, header string }{
		{"/openai/v1/chat/completions", "authorization"},
		{"/anthropic/v1/messages", "x-api-key"},
		{"/genai/v1beta/models/x:generateContent", "x-goog-api-key"},
		{"/v1/chat/completions", "authorization"}, // unprefixed defaults to openai
	}
	for _, c := range cases {
		post(t, edge.URL+c.path, `{"model":"p"}`, nil).Body.Close()
	}
	for i, c := range cases {
		got := (*reqs)[i].Header.Get(c.header)
		if !strings.Contains(got, upstreamCredential) {
			t.Errorf("%s: %s = %q, want the upstream credential", c.path, c.header, got)
		}
	}
}

func TestConfiguredCredentialHeaderReplacesEveryWireDefault(t *testing.T) {
	edge, reqs, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		_, _ = w.Write([]byte(`{"ok":true}`))
	})
	apiKeyHeader = "X-Custom" // pragma: allowlist secret — a header name, not a credential
	paths := []string{
		"/openai/v1/chat/completions",
		"/anthropic/v1/messages",
		"/genai/v1beta/models/x:generateContent",
	}
	for _, path := range paths {
		post(t, edge.URL+path, `{"model":"p"}`, map[string]string{
			"X-Custom": "agent-placeholder",
		}).Body.Close()
	}
	for i, path := range paths {
		headers := (*reqs)[i].Header
		if got := headers.Get("X-Custom"); got != upstreamCredential {
			t.Errorf("%s: X-Custom = %q, want the upstream credential", path, got)
		}
		if got := len(headers.Values("X-Custom")); got != 1 {
			t.Errorf("%s: got %d X-Custom values, want exactly one", path, got)
		}
		for _, absent := range []string{"authorization", "x-api-key", "x-goog-api-key"} {
			if got := headers.Get(absent); got != "" {
				t.Errorf("%s: custom auth also sent %s = %q", path, absent, got)
			}
		}
	}
	for _, call := range awaitRecords(t, len(paths)) {
		if _, ok := call.Headers["x-custom"]; ok {
			t.Errorf("custom credential header reached a call record: %v", call.Headers)
		}
	}
}

func TestAgentCredentialsNeverReachTheUpstream(t *testing.T) {
	edge, reqs, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		_, _ = w.Write([]byte(`{}`))
	})
	post(t, edge.URL+"/openai/v1/chat/completions", `{"model":"p"}`, map[string]string{
		"authorization": "Bearer sk-proxy",
		"x-api-key":     "sk-proxy",
	}).Body.Close()

	for k, vs := range (*reqs)[0].Header {
		for _, v := range vs {
			if strings.Contains(v, "sk-proxy") {
				t.Errorf("agent placeholder leaked upstream in %s: %s", k, v)
			}
		}
	}
}

// ── Forwarding correctness ──────────────────────────────────────────

func TestPinnedBodyIsSentWithAMatchingContentLength(t *testing.T) {
	edge, reqs, bods := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		_, _ = w.Write([]byte(`{}`))
	})
	// The pinned handle is much longer than the agent's, so a stale
	// Content-Length would truncate the body upstream.
	post(t, edge.URL+"/openai/v1/chat/completions", `{"model":"p"}`, nil).Body.Close()

	sent := (*bods)[0]
	var got map[string]any
	if err := json.Unmarshal(sent, &got); err != nil {
		t.Fatalf("upstream received malformed JSON (%v): %q", err, sent)
	}
	if got["model"] != "azure/gpt-5.4" {
		t.Errorf("upstream model = %v, want the pinned handle", got["model"])
	}
	if cl := (*reqs)[0].ContentLength; cl != int64(len(sent)) {
		t.Errorf("Content-Length = %d, body = %d bytes", cl, len(sent))
	}
}

func TestGeminiBodyIsNotPinnedBecauseTheModelIsInTheURL(t *testing.T) {
	edge, reqs, bods := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		_, _ = w.Write([]byte(`{}`))
	})
	body := `{"contents":[{"role":"user","parts":[{"text":"hi"}]}]}`
	post(t, edge.URL+"/genai/v1beta/models/gemini-3-flash:generateContent", body, nil).Body.Close()

	if string((*bods)[0]) != body {
		t.Errorf("gemini body was rewritten: %s", (*bods)[0])
	}
	if path := (*reqs)[0].URL.Path; path != "/v1beta/models/azure/gpt-5.4:generateContent" {
		t.Errorf("gemini path = %q, want the pinned handle in the URL", path)
	}
}

// ── The image placeholder ───────────────────────────────────────────

// stringsIn collects every string a decoded JSON value holds, keys included.
func stringsIn(v any) []string {
	switch t := v.(type) {
	case string:
		return []string{t}
	case map[string]any:
		var all []string
		for k, child := range t {
			all = append(append(all, k), stringsIn(child)...)
		}
		return all
	case []any:
		var all []string
		for _, child := range t {
			all = append(all, stringsIn(child)...)
		}
		return all
	}
	return nil
}

// An upstream serving DeepSeek refuses a request whose text holds the
// placeholder, and an encoder may have escaped any of its non-letters: Python's
// json.dumps the bars, Go's json.Marshal the angle brackets.
func TestTheImagePlaceholderIsBrokenHoweverTheBodySpellsIt(t *testing.T) {
	goEscaped, _ := json.Marshal(map[string]string{"content": "see " + imagePlaceholder + " here"})
	for name, body := range map[string]string{
		"raw":           `{"content":"see ` + imagePlaceholder + ` here"}`,
		"go json":       string(goEscaped),
		"python ascii":  `{"content":"see <\uff5cdeepseek_image\uff5c> here"}`,
		"uppercase hex": `{"content":"see <\uFF5Cdeepseek_image\uFF5C> here"}`,
		"all escaped":   `{"content":"see \u003C\uFf5cdeepseek_image\uff5C\u003E here"}`,
		"twice":         `{"content":"see ` + imagePlaceholder + ` here","x":"` + imagePlaceholder + `"}`,
	} {
		var got map[string]string
		if err := json.Unmarshal(breakImageToken([]byte(body)), &got); err != nil {
			t.Fatalf("%s: the broken body is not JSON: %v", name, err)
		}
		if want := "see " + brokenPlaceholder + " here"; got["content"] != want {
			t.Errorf("%s: content = %q, want %q", name, got["content"], want)
		}
		if x, ok := got["x"]; ok && x != brokenPlaceholder {
			t.Errorf("%s: second placeholder = %q, want %q", name, x, brokenPlaceholder)
		}
	}
}

// A tool call's arguments are JSON inside a JSON string, and a server's DeepSeek
// prompt encoder decodes them to render the call, twice when an agent encoded
// them twice: what they decode to must not hold the placeholder.
func TestTheImagePlaceholderIsBrokenInToolCallArguments(t *testing.T) {
	twice, _ := json.Marshal(`{"cmd":"grep -n '<\uff5cdeepseek_image\uff5c>' x.py"}`)
	for name, args := range map[string]string{
		"raw":          `{"cmd":"grep -n '` + imagePlaceholder + `' x.py"}`,
		"python ascii": `{"cmd":"grep -n '<\uff5cdeepseek_image\uff5c>' x.py"}`,
		"twice":        string(twice),
	} {
		body, _ := json.Marshal(map[string]any{"tool_calls": []any{map[string]any{"function": map[string]any{"arguments": args}}}})
		var outer struct {
			ToolCalls []struct{ Function struct{ Arguments string } } `json:"tool_calls"`
		}
		if err := json.Unmarshal(breakImageToken(body), &outer); err != nil {
			t.Fatalf("%s: the broken body is not JSON: %v", name, err)
		}
		arguments := outer.ToolCalls[0].Function.Arguments
		if name == "twice" {
			if err := json.Unmarshal([]byte(arguments), &arguments); err != nil {
				t.Fatalf("%s: the broken arguments are not a JSON string: %v", name, err)
			}
		}
		var inner map[string]string
		if err := json.Unmarshal([]byte(arguments), &inner); err != nil {
			t.Fatalf("%s: the broken arguments are not JSON: %v", name, err)
		}
		if want := "grep -n '" + brokenPlaceholder + "' x.py"; inner["cmd"] != want {
			t.Errorf("%s: cmd = %q, want %q", name, inner["cmd"], want)
		}
	}
}

// Text that only spells the placeholder's escapes, such as Python source a tool
// result shows, is not decoded by any server, and the edge leaves it as it is.
func TestEscapesSpelledInPlainTextAreLeftAlone(t *testing.T) {
	for _, body := range []string{
		`{"content":"TOKEN = \"<\\uff5cdeepseek_image\\uff5c>\""}`,
		`{"content":"<\\\\uff5cdeepseek_image\\\\uff5c>"}`,
		`{"tool_calls":[{"function":{"arguments":"{\"cmd\":\"echo '<\\\\uff5cdeepseek_image\\\\uff5c>'\"}"}}]}`,
	} {
		if got := string(breakImageToken([]byte(body))); got != body {
			t.Errorf("breakImageToken(%s) = %s, want it untouched", body, got)
		}
	}
}

// An Anthropic thinking block's signature covers its text, and the upstream
// refuses a block that comes back changed: breaking the placeholder there would
// fail the next call. Only such a block is left alone; a "signature" anywhere
// else is a word like any other.
func TestOnlyASignedThinkingBlockIsLeftAsTheUpstreamSignedIt(t *testing.T) {
	thinking := map[string]any{"type": "thinking", "thinking": "it checks " + imagePlaceholder, "signature": "c2lnbmVk"}
	broken := map[string]any{
		"empty signature": map[string]any{"type": "thinking", "thinking": imagePlaceholder, "signature": ""},
		"tool input":      map[string]any{"type": "tool_use", "id": "t1", "name": "edit", "input": map[string]any{"signature": "def f()", "body": imagePlaceholder}},
		"schema property": map[string]any{"name": "edit", "input_schema": map[string]any{"properties": map[string]any{"signature": map[string]any{"type": "string"}, "body": map[string]any{"description": imagePlaceholder}}}},
		"gemini part":     map[string]any{"text": imagePlaceholder, "thoughtSignature": "c2lnbmVk"},
	}
	body, _ := json.Marshal(map[string]any{"signature": "top", "signed": thinking, "broken": broken})
	var got struct {
		Signed map[string]string
		Broken map[string]any
	}
	if err := json.Unmarshal(breakImageToken(body), &got); err != nil {
		t.Fatalf("the broken body is not JSON: %v", err)
	}
	if got.Signed["thinking"] != "it checks "+imagePlaceholder || got.Signed["signature"] != "c2lnbmVk" {
		t.Errorf("signed thinking block changed: %v", got.Signed)
	}
	for name, v := range got.Broken {
		for _, s := range stringsIn(v) {
			if strings.Contains(s, imagePlaceholder) {
				t.Errorf("%s: the placeholder went up whole in %q", name, s)
			}
		}
	}
}

func TestABodyWithoutThePlaceholderIsLeftByteForByte(t *testing.T) {
	for _, body := range []string{
		`{"content":"deepseek_image is a word, <|deepseek_image|> has ASCII bars"}`,
		`{"content":"\uff5cdeepseek_image\uff5c without its brackets"}`,
		"not json at all",
	} {
		if got := string(breakImageToken([]byte(body))); got != body {
			t.Errorf("breakImageToken(%s) = %s, want it untouched", body, got)
		}
	}
}

// pin forwards a body that is not one JSON value as it came, and so does the
// break: decoding only the first value would drop the rest.
func TestABodyWithDataAfterItsValueIsForwardedAsItCame(t *testing.T) {
	body := `{"a":"` + imagePlaceholder + `"} {"b":2}`
	if got := string(breakImageToken([]byte(body))); got != body {
		t.Errorf("breakImageToken(%s) = %s, want it untouched", body, got)
	}
	var got map[string]string
	if err := json.Unmarshal(breakImageToken([]byte(`{"a":"`+imagePlaceholder+`"}`+"\n")), &got); err != nil || got["a"] != brokenPlaceholder {
		t.Errorf("a trailing newline is not data: got %v (%v)", got, err)
	}
}

// Through the whole handler, on every wire and pinned or not (Gemini's body is
// never pinned): nothing upstream holds the placeholder, while the record keeps
// the request as the agent sent it (rule 6), placeholder included.
func TestTheImagePlaceholderNeverReachesTheUpstreamButStaysInTheRecord(t *testing.T) {
	for _, wc := range wireCases {
		t.Run(wc.name, func(t *testing.T) {
			edge, _, bods := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
				_, _ = w.Write([]byte(wc.resp))
			})
			body := strings.Replace(wc.req, `"hi"`, `"cat `+imagePlaceholder+`"`, 1)
			post(t, edge.URL+wc.path, body, nil).Body.Close()

			var sent any
			if err := json.Unmarshal((*bods)[0], &sent); err != nil {
				t.Fatalf("upstream received malformed JSON (%v): %s", err, (*bods)[0])
			}
			broken := false
			for _, s := range stringsIn(sent) {
				if strings.Contains(s, imagePlaceholder) {
					t.Errorf("upstream received the placeholder in %q", s)
				}
				broken = broken || s == "cat "+brokenPlaceholder
			}
			if !broken {
				t.Errorf("upstream did not receive the broken placeholder: %s", (*bods)[0])
			}
			if got := records(t)[0].Request; got != body {
				t.Errorf("record request = %s, want the agent's body verbatim %s", got, body)
			}
		})
	}
}

func TestHopByHopResponseHeadersAreNotForwarded(t *testing.T) {
	edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("connection", "close")
		w.Header().Set("x-keep-me", "yes")
		_, _ = w.Write([]byte(`{}`))
	})
	resp := post(t, edge.URL+"/openai/v1/chat/completions", `{"model":"p"}`, nil)
	defer resp.Body.Close()

	if resp.Header.Get("x-keep-me") != "yes" {
		t.Error("a benign upstream header was dropped")
	}
	if got := records(t)[0].RespHead["Connection"]; got != "" {
		t.Errorf("hop-by-hop header recorded/forwarded: %q", got)
	}
}

func TestCredentialResponseHeadersAreNotForwardedOrRecorded(t *testing.T) {
	edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		for _, name := range []string{"Authorization", "x-api-key", "x-goog-api-key", "CUSTOM_API_KEY"} {
			w.Header().Set(name, upstreamCredential)
		}
		w.Header().Set("x-keep-me", "yes")
		_, _ = w.Write([]byte(`{}`))
	})
	apiKeyHeader = "CUSTOM_API_KEY" // pragma: allowlist secret — a header name, not a credential
	resp := post(t, edge.URL+"/openai/v1/chat/completions", `{"model":"p"}`, nil)
	defer resp.Body.Close()

	rec := records(t)[0]
	for _, name := range []string{"Authorization", "x-api-key", "x-goog-api-key", "CUSTOM_API_KEY"} {
		if got := resp.Header.Get(name); got != "" {
			t.Errorf("credential response header %s reached the agent: %q", name, got)
		}
		if got := rec.RespHead[http.CanonicalHeaderKey(name)]; got != "" {
			t.Errorf("credential response header %s reached the record: %q", name, got)
		}
	}
	if got := resp.Header.Get("x-keep-me"); got != "yes" {
		t.Errorf("benign response header = %q, want yes", got)
	}
}

// ── Streaming (rule 11) ─────────────────────────────────────────────

func TestResponseIsNotBufferedBeforeTheAgentSeesIt(t *testing.T) {
	release := make(chan struct{})
	edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("content-type", "text/event-stream")
		_, _ = io.WriteString(w, "data: first\n\n")
		w.(http.Flusher).Flush()
		<-release // hold the stream open: a buffering proxy would block here
		_, _ = io.WriteString(w, "data: second\n\n")
	})
	defer close(release)

	resp := post(t, edge.URL+"/openai/v1/chat/completions", `{"model":"p","stream":true}`, nil)
	defer resp.Body.Close()

	first := make([]byte, len("data: first\n\n"))
	done := make(chan error, 1)
	go func() { _, err := io.ReadFull(resp.Body, first); done <- err }()

	select {
	case err := <-done:
		if err != nil {
			t.Fatalf("reading the first chunk: %v", err)
		}
		if string(first) != "data: first\n\n" {
			t.Errorf("first chunk = %q", first)
		}
	case <-time.After(3 * time.Second):
		t.Fatal("the first chunk never arrived while the upstream held the stream — the edge buffered it")
	}
}

func TestChunkTimingsAreRecordedInOrder(t *testing.T) {
	edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		for i := 0; i < 3; i++ {
			_, _ = io.WriteString(w, "data: x\n\n")
			w.(http.Flusher).Flush()
			time.Sleep(20 * time.Millisecond)
		}
	})
	resp := post(t, edge.URL+"/openai/v1/chat/completions", `{"model":"p","stream":true}`, nil)
	_, _ = io.Copy(io.Discard, resp.Body) // read the stream out before asserting on it
	resp.Body.Close()

	c := records(t)[0]
	if len(c.Chunks) < 2 {
		t.Fatalf("recorded %d chunks, want the stream split across several", len(c.Chunks))
	}
	for i := 1; i < len(c.Chunks); i++ {
		if c.Chunks[i][0] < c.Chunks[i-1][0] {
			t.Errorf("chunk %d arrived before chunk %d", i, i-1)
		}
	}
	// Time to first token is the first chunk's offset — recorded once, not
	// stored twice.
	if c.TotalMs < c.Chunks[0][0] {
		t.Errorf("total_ms %v < first chunk at %v", c.TotalMs, c.Chunks[0][0])
	}
}

// ── Retries ─────────────────────────────────────────────────────────

func TestUpstreamErrorStatusIsPassedThroughWithoutRetrying(t *testing.T) {
	calls := 0
	edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		calls++
		w.WriteHeader(http.StatusInternalServerError)
		_, _ = w.Write([]byte(`{"error":"upstream said no"}`))
	})
	resp := post(t, edge.URL+"/openai/v1/chat/completions", `{"model":"p"}`, nil)
	defer resp.Body.Close()

	if resp.StatusCode != http.StatusInternalServerError {
		t.Errorf("status = %d, want the upstream's 500 passed through", resp.StatusCode)
	}
	if calls != 1 {
		t.Errorf("upstream called %d times — a 5xx must not be retried", calls)
	}
	if c := records(t)[0]; c.Status != http.StatusInternalServerError || c.Retries != 0 {
		t.Errorf("recorded status=%d retries=%d, want 500 and 0", c.Status, c.Retries)
	}
}

func TestUnreachableUpstreamRetriesThenRecordsTheFailure(t *testing.T) {
	edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {})
	base = "http://127.0.0.1:1" // nothing listens here
	maxRetries = 1

	resp := post(t, edge.URL+"/openai/v1/chat/completions", `{"model":"p"}`, nil)
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusBadGateway {
		t.Errorf("status = %d, want 502", resp.StatusCode)
	}
	c := records(t)[0]
	if c.Retries != 1 {
		t.Errorf("recorded retries = %d, want 1", c.Retries)
	}
	if c.Status != http.StatusBadGateway {
		t.Errorf("recorded status = %d, want 502", c.Status)
	}
}

// ── Record integrity ────────────────────────────────────────────────

func TestConcurrentCallsProduceOneValidRecordEach(t *testing.T) {
	edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		_, _ = w.Write([]byte(`{"ok":true}`))
	})
	var wg sync.WaitGroup
	for i := 0; i < 20; i++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			post(t, edge.URL+"/openai/v1/chat/completions", `{"model":"p"}`, nil).Body.Close()
		}()
	}
	wg.Wait()

	if got := len(awaitRecords(t, 20)); got != 20 {
		t.Errorf("wrote %d records for 20 concurrent calls", got)
	}
}

func TestOversizeBodiesAreClippedAndFlagged(t *testing.T) {
	edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		_, _ = w.Write([]byte(strings.Repeat("y", 4096)))
	})
	prev := maxRecord
	maxRecord = 128
	defer func() { maxRecord = prev }()

	post(t, edge.URL+"/openai/v1/chat/completions",
		`{"model":"p","pad":"`+strings.Repeat("x", 4096)+`"}`, nil).Body.Close()

	c := records(t)[0]
	if !c.Truncated {
		t.Error("an oversize exchange was recorded without the truncated flag")
	}
	if len(c.Request) > maxRecord {
		t.Errorf("recorded request is %d bytes, cap is %d", len(c.Request), maxRecord)
	}
}

// A GLM reasoning reply streamed about 11.4 MB (about 260 B of SSE per delta),
// and under an 8 MiB cap its record lost the closing usage and [DONE]. The
// default cap keeps a stream that long whole.
func TestTheDefaultCapKeepsATwelveMiBStreamWhole(t *testing.T) {
	delta := "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"" + strings.Repeat("r", 200) + "\"}}]}\n\n"
	usage := "data: {\"choices\":[],\"usage\":{\"completion_tokens\":128000}}\n\ndata: [DONE]\n\n"
	edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		for n := 0; n < 12<<20; n += len(delta) {
			_, _ = io.WriteString(w, delta)
		}
		_, _ = io.WriteString(w, usage)
	})

	resp := post(t, edge.URL+"/openai/v1/chat/completions", `{"model":"p","stream":true}`, nil)
	_, _ = io.Copy(io.Discard, resp.Body)
	resp.Body.Close()

	c := records(t)[0]
	if c.Truncated || !strings.HasSuffix(c.Response, usage) {
		t.Errorf("a 12 MiB stream was cut at the default cap (%d bytes, truncated=%v): "+
			"its usage and [DONE] are lost", maxRecord, c.Truncated)
	}
}

// Raising only EDGE_MAX_REQUEST_BYTES must not bring back cut requests: the
// record cap's default follows the request limit. Checked in a child process,
// since both are read from the environment once, at start.
func TestTheRecordCapFollowsARaisedRequestLimit(t *testing.T) {
	if os.Getenv("EDGE_CAP_CHILD") == "1" {
		fmt.Println("record", maxRecord, "request", maxRequest)
		if maxRecord < maxRequest {
			os.Exit(1)
		}
		os.Exit(0)
	}
	cmd := exec.Command(os.Args[0], "-test.run=^TestTheRecordCapFollowsARaisedRequestLimit$")
	cmd.Env = append(os.Environ(), "EDGE_CAP_CHILD=1", "EDGE_MAX_REQUEST_BYTES=134217728")
	cmd.Env = slices.DeleteFunc(cmd.Env, func(e string) bool { return strings.HasPrefix(e, "EDGE_MAX_RECORD_BYTES=") })
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Errorf("with EDGE_MAX_REQUEST_BYTES raised to 128 MiB, a request the edge forwards "+
			"is still cut at the record cap: %v\n%s", err, out)
	}
}

// pi's OSWorld requests carry every screenshot so far, and they passed 8 MiB after
// about four. A cut request is not JSON, so a replay skipped it and every call
// after it. The edge already holds a request whole up to EDGE_MAX_REQUEST_BYTES,
// so the default cap records whole every request the edge forwards.
func TestTheDefaultCapRecordsAForwardedRequestWhole(t *testing.T) {
	edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		_, _ = io.WriteString(w, `{"choices":[]}`)
	})
	screenshots := base64.StdEncoding.EncodeToString(incompressible(t, 15<<20))
	body := `{"model":"p","messages":[{"role":"user","content":[{"type":"image_url","image_url":{"url":"data:image/png;base64,` +
		screenshots + `"}}]}]}`
	resp := post(t, edge.URL+"/openai/v1/chat/completions", body, nil)
	_, _ = io.Copy(io.Discard, resp.Body)
	resp.Body.Close()
	if c := records(t)[0]; c.Truncated || c.Request != body {
		t.Errorf("a %d MiB request was recorded as %d bytes (truncated=%v): a replay cannot resend it",
			len(body)>>20, len(c.Request), c.Truncated)
	}
}

// Each request repeats the one before, and that repetition is what the .zst
// encoder removes, but only if its window reaches back past a whole record. At
// klauspost's default 8 MiB window, two 10 MiB records compressed alone.
func TestTheCompressedRecordReachesThePreviousLongRecord(t *testing.T) {
	out = filepath.Join(t.TempDir(), "calls.jsonl.zst")
	t.Cleanup(closeRecord)
	first := base64.StdEncoding.EncodeToString(incompressible(t, 15<<19)) // 10 MiB of base64
	record(call{Path: "/openai/v1/chat/completions", Status: 200, Request: first})
	record(call{Path: "/openai/v1/chat/completions", Status: 200, Request: first + "the next turn"})

	raw, err := os.ReadFile(out)
	if err != nil {
		t.Fatal(err)
	}
	if len(raw) > len(first) {
		t.Errorf("two records of %d bytes, the second repeating the first, compressed to %d bytes: "+
			"the encoder's window does not reach the previous record", len(first), len(raw))
	}
	if cs := awaitZstdRecords(t, 2); cs[1].Request != first+"the next turn" {
		t.Errorf("the second record decoded to %d bytes, want %d", len(cs[1].Request), len(first)+13)
	}
}

// pi's OSWorld requests carry every screenshot so far, and a screenshot's PNG
// data repeats short runs of bytes. SpeedBetterCompression indexes the matches
// those runs give into a table too small to still hold the previous record once
// records pass about 13 MB, and from there each call added 10 to 13 MB to the
// file. Random screenshots, which repeat nothing within themselves, never
// showed it.
func TestTheCompressedRecordReachesThePreviousRecordOfScreenshots(t *testing.T) {
	out = filepath.Join(t.TempDir(), "calls.jsonl.zst")
	t.Cleanup(closeRecord)
	runs := incompressible(t, 4096*24) // the runs a screenshot repeats
	shot := func() string {
		png := incompressible(t, 3<<18) // 768 KiB
		for i := 0; i+48 <= len(png); i += 48 {
			r := int(png[i+24])<<8 | int(png[i+25])
			copy(png[i:i+24], runs[r%4096*24:]) // every other 24 bytes repeat a run
		}
		return base64.StdEncoding.EncodeToString(png)
	}
	shots := make([]string, 20) // 20 MiB of base64
	for i := range shots {
		shots[i] = shot()
	}
	first := strings.Join(shots, ",")
	next := first + "," + shot()
	record(call{Path: "/openai/v1/chat/completions", Status: 200, Request: first})
	before, err := os.Stat(out)
	if err != nil {
		t.Fatal(err)
	}
	record(call{Path: "/openai/v1/chat/completions", Status: 200, Request: next})

	after, err := os.Stat(out)
	if err != nil {
		t.Fatal(err)
	}
	if grew := after.Size() - before.Size(); grew > 2<<20 {
		t.Errorf("a record repeating the previous %d bytes and adding one %d-byte screenshot added %d bytes, "+
			"against %d for the first: the encoder lost the previous record", len(first), len(next)-len(first)-1, grew, before.Size())
	}
	if cs := awaitZstdRecords(t, 2); cs[1].Request != next {
		t.Errorf("the second record decoded to %d bytes, want %d", len(cs[1].Request), len(next))
	}
}

// models/replay reads these records with ruzstd, which refuses a window over
// its DEFAULT_MAX_WINDOW_SIZE of 100 MiB, so a larger one would replay nothing.
// No reader in this repo has a lower limit.
func TestTheCompressedRecordDecodesWithinTheReplayModelsWindowLimit(t *testing.T) {
	out = filepath.Join(t.TempDir(), "calls.jsonl.zst")
	t.Cleanup(closeRecord)
	record(call{Path: "/openai/v1/chat/completions", Status: 200, Request: `{"model":"p"}`})

	raw, err := os.ReadFile(out)
	if err != nil {
		t.Fatal(err)
	}
	d, err := zstd.NewReader(nil, zstd.WithDecoderMaxWindow(100<<20))
	if err != nil {
		t.Fatal(err)
	}
	defer d.Close()
	if _, err := d.DecodeAll(raw, nil); err != nil {
		t.Errorf("a decoder limited to a 100 MiB window, as models/replay's is, cannot read the record: %v", err)
	}
}

// incompressible returns n random bytes, which repeat nothing, as JPEG data
// looks to zstd.
func incompressible(t *testing.T, n int) []byte {
	t.Helper()
	b := make([]byte, n)
	if _, err := rand.Read(b); err != nil {
		t.Fatal(err)
	}
	return b
}

// ── Replay ──────────────────────────────────────────────────────────

// An agent that hangs up mid-stream must not leave the edge reading upstream
// forever, and the partial exchange must still be recorded.
func TestAgentDisconnectStopsTheStreamAndStillRecords(t *testing.T) {
	upstreamDone := make(chan int, 1)
	edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		sent := 0
		for i := 0; i < 50; i++ {
			if _, err := io.WriteString(w, "data: x\n\n"); err != nil {
				break
			}
			w.(http.Flusher).Flush()
			sent++
			time.Sleep(10 * time.Millisecond)
		}
		upstreamDone <- sent
	})

	resp := post(t, edge.URL+"/openai/v1/chat/completions", `{"model":"p","stream":true}`, nil)
	resp.Body.Close() // hang up immediately

	c := records(t)[0]
	if c.Status != http.StatusOK {
		t.Errorf("recorded status = %d, want the 200 the upstream sent", c.Status)
	}
	select {
	case sent := <-upstreamDone:
		if sent >= 50 {
			t.Error("the edge kept draining the upstream after the agent hung up")
		}
	case <-time.After(3 * time.Second):
		t.Error("upstream never stopped after the agent hung up")
	}
}

// Gemini requests a stream with ?alt=sse, so a dropped query silently turns a
// streamed call into a buffered one.
func TestQueryStringSurvivesTheHop(t *testing.T) {
	edge, reqs, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		_, _ = w.Write([]byte(`{}`))
	})
	post(t, edge.URL+"/genai/v1beta/models/gemini-3-flash:streamGenerateContent?alt=sse&x=1",
		`{"contents":[]}`, nil).Body.Close()

	got := (*reqs)[0].URL.RawQuery
	if got != "alt=sse&x=1" {
		t.Errorf("upstream query = %q, want alt=sse&x=1", got)
	}
}

// A GET (model discovery) has no body to pin and must still pass through.
func TestNonPostRequestsPassThrough(t *testing.T) {
	edge, reqs, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		_, _ = w.Write([]byte(`{"object":"list","data":[]}`))
	})
	resp, err := http.Get(edge.URL + "/openai/v1/models")
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()

	if resp.StatusCode != http.StatusOK {
		t.Errorf("GET /v1/models -> %d", resp.StatusCode)
	}
	if (*reqs)[0].Method != http.MethodGet || (*reqs)[0].URL.Path != "/v1/models" {
		t.Errorf("upstream saw %s %s", (*reqs)[0].Method, (*reqs)[0].URL.Path)
	}
}

// An empty upstream body must still produce a well-formed record.
func TestEmptyResponseStillRecords(t *testing.T) {
	edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		w.WriteHeader(http.StatusNoContent)
	})
	post(t, edge.URL+"/openai/v1/chat/completions", `{"model":"p"}`, nil).Body.Close()

	c := records(t)[0]
	if c.Status != http.StatusNoContent {
		t.Errorf("status = %d, want 204", c.Status)
	}
	if c.Response != "" || len(c.Chunks) != 0 {
		t.Errorf("empty response recorded as %q / %d chunks", c.Response, len(c.Chunks))
	}
}

// ── Startup and readiness (main's decisions) ────────────────────────

func TestConfigErrorRequiresAnUpstream(t *testing.T) {
	prev := base
	base = ""
	defer func() { base = prev }()

	if err := configError(); err == nil || !strings.Contains(err.Error(), "EDGE_API_BASE") {
		t.Errorf("missing upstream gave %v, want a named refusal", err)
	}
}

func TestConfigErrorAcceptsAValidSetup(t *testing.T) {
	prev := base
	base = "http://upstream"
	defer func() { base = prev }()

	if err := configError(); err != nil {
		t.Errorf("valid config refused: %v", err)
	}
}

func TestConfigErrorAcceptsAProviderCustomCredentialHeader(t *testing.T) {
	prevBase, prevKey, prevHeader, prevGateway := base, apiKey, apiKeyHeader, upstreamIsGateway
	defer func() {
		base, apiKey, apiKeyHeader, upstreamIsGateway = prevBase, prevKey, prevHeader, prevGateway
	}()
	base, apiKey, apiKeyHeader, upstreamIsGateway = "http://upstream", upstreamCredential, "CUSTOM_API_KEY", false

	if err := configError(); err != nil {
		t.Errorf("valid custom credential header refused: %v", err)
	}
}

func TestConfigErrorRefusesInvalidCredentialHeaders(t *testing.T) {
	prevBase, prevHeader, prevGateway := base, apiKeyHeader, upstreamIsGateway
	defer func() {
		base, apiKeyHeader, upstreamIsGateway = prevBase, prevHeader, prevGateway
	}()
	base, upstreamIsGateway = "http://upstream", false

	for _, tc := range []struct{ name, why string }{
		{"CUSTOM API KEY", "valid HTTP header name"},
		{"CUSTOM:KEY", "valid HTTP header name"},
		{"CUSTOM-KEY-é", "valid HTTP header name"},
		{"CUSTOM\rKEY", "valid HTTP header name"},
		{"CUSTOM\nKEY", "valid HTTP header name"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			apiKeyHeader = tc.name // pragma: allowlist secret — invalid header-name test case
			if err := configError(); err == nil || !strings.Contains(err.Error(), tc.why) {
				t.Errorf("EDGE_API_KEY_HEADER=%q gave %v, want a refusal naming %q", tc.name, err, tc.why)
			}
		})
	}
}

func TestConfigErrorRefusesACustomHeaderWithoutACredential(t *testing.T) {
	prevBase, prevKey, prevHeader, prevGateway := base, apiKey, apiKeyHeader, upstreamIsGateway
	defer func() {
		base, apiKey, apiKeyHeader, upstreamIsGateway = prevBase, prevKey, prevHeader, prevGateway
	}()
	base, apiKey, apiKeyHeader, upstreamIsGateway = "http://upstream", "", "CUSTOM_API_KEY", false

	if err := configError(); err == nil || !strings.Contains(err.Error(), "EDGE_API_KEY is empty") {
		t.Errorf("custom header without a credential gave %v, want a named refusal", err)
	}
}

func TestConfigErrorRefusesACustomCredentialHeaderForAGateway(t *testing.T) {
	prevBase, prevHeader, prevGateway := base, apiKeyHeader, upstreamIsGateway
	defer func() {
		base, apiKeyHeader, upstreamIsGateway = prevBase, prevHeader, prevGateway
	}()
	base, apiKeyHeader, upstreamIsGateway = "http://gateway", "CUSTOM_API_KEY", true

	if err := configError(); err == nil || !strings.Contains(err.Error(), "provider upstream") {
		t.Errorf("custom auth with a gateway gave %v, want a provider-only refusal", err)
	}
}

func TestHealthProbeReportsReadiness(t *testing.T) {
	// Nothing listening on this port: the probe must fail, or a crashed edge
	// would look healthy to an orchestrator.
	if code := probeHealth(":1"); code != 1 {
		t.Errorf("probe against a dead port = %d, want 1", code)
	}

	mux := http.NewServeMux()
	mux.HandleFunc("/health", func(w http.ResponseWriter, _ *http.Request) {
		_, _ = w.Write([]byte("ok"))
	})
	srv := &http.Server{Handler: mux}
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer ln.Close()
	go func() { _ = srv.Serve(ln) }()
	defer srv.Close()

	port := ln.Addr().(*net.TCPAddr).Port
	if code := probeHealth(":" + strconv.Itoa(port)); code != 0 {
		t.Errorf("probe against a live edge = %d, want 0", code)
	}
}

// ── Request bounds ──────────────────────────────────────────────────

func TestOversizeRequestIsRefusedNotForwardedUnpinned(t *testing.T) {
	upstreamCalls := 0
	edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		upstreamCalls++
		_, _ = w.Write([]byte(`{}`))
	})
	prev := maxRequest
	maxRequest = 256
	defer func() { maxRequest = prev }()

	resp := post(t, edge.URL+"/openai/v1/chat/completions",
		`{"model":"p","pad":"`+strings.Repeat("x", 4096)+`"}`, nil)
	defer resp.Body.Close()

	if resp.StatusCode != http.StatusRequestEntityTooLarge {
		t.Errorf("status = %d, want 413", resp.StatusCode)
	}
	if upstreamCalls != 0 {
		t.Error("an unpinnable request was forwarded upstream anyway — model authority broken")
	}
	if c := records(t)[0]; c.Status != http.StatusRequestEntityTooLarge || !c.Truncated {
		t.Errorf("refusal recorded as status=%d truncated=%v", c.Status, c.Truncated)
	}
}

func TestRequestAtTheLimitStillGoesThrough(t *testing.T) {
	edge, bodsReqs, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		_, _ = w.Write([]byte(`{}`))
	})
	prev := maxRequest
	maxRequest = 4096
	defer func() { maxRequest = prev }()

	body := `{"model":"p","pad":"` + strings.Repeat("x", 100) + `"}`
	resp := post(t, edge.URL+"/openai/v1/chat/completions", body, nil)
	defer resp.Body.Close()

	if resp.StatusCode != http.StatusOK {
		t.Errorf("a request under the cap got %d", resp.StatusCode)
	}
	if len(*bodsReqs) != 1 {
		t.Errorf("upstream saw %d requests, want 1", len(*bodsReqs))
	}
}

// An OUT ending .zst is written through one encoder held open for the run, so
// the compressor sees across records — each request repeats the whole
// conversation, which is where the ratio comes from. The process is SIGKILLed,
// never closed, so the file must be a complete zstd stream after every record.
func TestZstdRecordIsReadableWhileStillBeingWritten(t *testing.T) {
	dir := t.TempDir()
	out = filepath.Join(dir, "calls.jsonl.zst")
	t.Cleanup(func() {
		mu.Lock()
		defer mu.Unlock()
		if recZstd != nil {
			recZstd.Close()
			recZstd = nil
		}
		if recFile != nil {
			recFile.Close()
			recFile = nil
		}
		recPath = ""
	})

	for i := range 3 {
		record(call{Path: "/v1/messages", Wire: "anthropic", Status: 200 + i})
	}

	// Deliberately NOT closed: this is what a reader of a live run sees.
	raw, err := os.ReadFile(out)
	if err != nil {
		t.Fatal(err)
	}
	d, err := zstd.NewReader(nil)
	if err != nil {
		t.Fatal(err)
	}
	defer d.Close()
	got, err := d.DecodeAll(raw, nil)
	if err != nil {
		t.Fatalf("the record is not a complete zstd stream: %v", err)
	}
	var n int
	for _, ln := range strings.Split(strings.TrimSpace(string(got)), "\n") {
		if ln == "" {
			continue
		}
		var c call
		if err := json.Unmarshal([]byte(ln), &c); err != nil {
			t.Fatalf("record %d not JSON: %v", n, err)
		}
		if c.Status != 200+n {
			t.Fatalf("record %d: status %d", n, c.Status)
		}
		n++
	}
	if n != 3 {
		t.Fatalf("recovered %d of 3 records", n)
	}
}

// `cat` hands a reader in the container the records as JSON lines, so it needs
// no zstd of its own: a terminal-bench grader checks them for the answers, and
// takes `"truncated":true` as a record it cannot call clean (#826).
func TestCatWritesTheRecordsOfALiveRecordAsJSONLines(t *testing.T) {
	recorderInTempDir(t)
	for i := range 3 {
		record(call{Path: "/v1/messages", Wire: "anthropic", Status: 200 + i, Truncated: i == 2})
	}

	// The record is still open, as a grader finds it.
	var got bytes.Buffer
	if err := catRecord(out, &got); err != nil {
		t.Fatal(err)
	}
	lines := strings.Split(strings.TrimSuffix(got.String(), "\n"), "\n")
	if len(lines) != 3 {
		t.Fatalf("cat wrote %d lines, want 3:\n%s", len(lines), got.String())
	}
	for i, ln := range lines {
		var c call
		if err := json.Unmarshal([]byte(ln), &c); err != nil || c.Status != 200+i {
			t.Fatalf("line %d is not record %d: %q (%v)", i, i, ln, err)
		}
		if strings.Contains(ln, `"truncated":true`) != (i == 2) {
			t.Fatalf("line %d marks truncation wrongly: %q", i, ln)
		}
	}
}

func TestCatCopiesAPlainRecordAndFailsOnAMissingOne(t *testing.T) {
	dir := t.TempDir()
	plain := filepath.Join(dir, "calls.jsonl")
	if err := os.WriteFile(plain, []byte("{\"status\":200}\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	var got bytes.Buffer
	if err := catRecord(plain, &got); err != nil || got.String() != "{\"status\":200}\n" {
		t.Fatalf("cat of a plain record: %q, %v", got.String(), err)
	}
	if err := catRecord(filepath.Join(dir, "none.jsonl.zst"), io.Discard); err == nil {
		t.Fatal("cat of a missing record succeeded; a grader would read it as clean")
	}
}

// /output is s3fs, which uploads a dirty file on fsync or close and never while
// it sits open and quiet — so flushing the encoder left a running task's record
// inside its container (measured: 8.7MB local, no object at all). These fail
// without the sync; `syncFile` is the seam, an fsync being unobservable here.

func recorderInTempDir(t *testing.T) {
	t.Helper()
	out = filepath.Join(t.TempDir(), "calls.jsonl.zst")
	real := syncFile
	mu.Lock()
	lastSync = time.Time{}
	mu.Unlock()
	t.Cleanup(func() {
		mu.Lock()
		defer mu.Unlock()
		if recZstd != nil {
			recZstd.Close()
			recZstd = nil
		}
		if recFile != nil {
			recFile.Close()
			recFile = nil
		}
		recPath, syncFile, lastSync = "", real, time.Time{}
	})
}

func TestTheRecordIsSyncedOnceAWindowSoAReaderSeesARunningTask(t *testing.T) {
	recorderInTempDir(t)
	var synced int
	syncFile = func(*os.File) error { synced++; return nil }

	for range 5 {
		record(call{Path: "/v1/messages", Wire: "anthropic", Status: 200})
	}
	if synced != 1 {
		t.Fatalf("synced %d times for 5 records, want 1: 0 means the object store "+
			"holds nothing until the task ends, >1 re-uploads the whole object", synced)
	}

	mu.Lock()
	lastSync = time.Now().Add(-2 * syncEvery)
	mu.Unlock()
	record(call{Path: "/v1/messages", Wire: "anthropic", Status: 200})
	if synced != 2 {
		t.Fatalf("synced %d times after the window elapsed, want 2", synced)
	}
}

func TestRepointingOUTSyncsTheNewFileImmediately(t *testing.T) {
	recorderInTempDir(t)
	var synced int
	syncFile = func(*os.File) error { synced++; return nil }

	record(call{Path: "/v1/messages", Wire: "anthropic", Status: 200})
	// A new file must not wait out the window the previous one just used.
	out = filepath.Join(t.TempDir(), "calls-2.jsonl.zst")
	record(call{Path: "/v1/messages", Wire: "anthropic", Status: 200})

	if synced != 2 {
		t.Fatalf("synced %d times across two files, want 2", synced)
	}
}

// ── Every wire, end to end ──────────────────────────────────────────
//
// The unit tests above exercise pin/wireFor/safeHeaders on their own. These
// drive the three wires an agent actually speaks — OpenAI, Anthropic, Gemini —
// through the whole handler, because that is where the two properties the edge
// exists for can break per format: the model it plants (rule 2) and the record
// it saves (rules 6-8). A bug here is invisible on the other two wires.

type wireCase struct {
	name     string
	wire     string // the protocol namespace it arrives on
	path     string // as the agent calls it
	upstream string // what a bare provider upstream must see
	req      string // a body of that format, naming the agent's own model
	agentTag string // the model the agent named, as it appears in its request
	resp     string // a response of that format
	sse      []string
	stream   string // the streaming path, when it differs
	auth     string // the header this wire's credential goes in
}

var wireCases = []wireCase{{
	name:     "openai-chat",
	wire:     "openai",
	path:     "/openai/v1/chat/completions",
	upstream: "/v1/chat/completions",
	req:      `{"model":"gpt-4o-mini","messages":[{"role":"user","content":"hi"}],"tools":[{"type":"function","function":{"name":"grep","parameters":{"type":"object"}}}]}`,
	agentTag: "gpt-4o-mini",
	resp:     `{"id":"chatcmpl-1","object":"chat.completion","model":"gpt-4o-mini","choices":[{"index":0,"message":{"role":"assistant","content":"hello"},"finish_reason":"stop"}],"usage":{"prompt_tokens":11,"completion_tokens":3,"total_tokens":14}}`,
	sse: []string{
		`data: {"id":"chatcmpl-1","object":"chat.completion.chunk","choices":[{"delta":{"role":"assistant"}}]}` + "\n\n",
		`data: {"id":"chatcmpl-1","object":"chat.completion.chunk","choices":[{"delta":{"content":"hello"}}]}` + "\n\n",
		// What `stream_options.include_usage` buys: without it this wire ends
		// a stream without ever saying what it cost.
		`data: {"id":"chatcmpl-1","object":"chat.completion.chunk","choices":[],"usage":{"prompt_tokens":11,"completion_tokens":3,"total_tokens":14}}` + "\n\n",
		"data: [DONE]\n\n",
	},
	auth: "authorization",
}, {
	name:     "openai-responses",
	wire:     "openai",
	path:     "/openai/v1/responses",
	upstream: "/v1/responses",
	req:      `{"model":"gpt-5.4","input":[{"role":"user","content":"hi"}],"reasoning":{"effort":"low"}}`,
	agentTag: "gpt-5.4",
	resp:     `{"id":"resp_1","object":"response","model":"gpt-5.4","output":[{"type":"message","content":[{"type":"output_text","text":"hello"}]}],"usage":{"input_tokens":11,"output_tokens":3}}`,
	sse: []string{
		"event: response.output_text.delta\ndata: {\"delta\":\"hey\"}\n\n",
		"event: response.completed\ndata: {\"response\":{\"id\":\"resp_1\",\"usage\":{\"input_tokens\":11,\"output_tokens\":3}}}\n\n",
	},
	auth: "authorization",
}, {
	name:     "anthropic",
	wire:     "anthropic",
	path:     "/anthropic/v1/messages",
	upstream: "/v1/messages",
	req:      `{"model":"claude-sonnet-4-5","max_tokens":64,"messages":[{"role":"user","content":"hi"}],"tools":[{"name":"grep","input_schema":{"type":"object"}}]}`,
	agentTag: "claude-sonnet-4-5",
	resp:     `{"id":"msg_1","type":"message","role":"assistant","model":"claude-sonnet-4-5","content":[{"type":"text","text":"hello"}],"stop_reason":"end_turn","usage":{"input_tokens":11,"output_tokens":3}}`,
	sse: []string{
		"event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\",\"usage\":{\"input_tokens\":11,\"output_tokens\":0}}}\n\n",
		"event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"hello\"}}\n\n",
		"event: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":3}}\n\n",
	},
	auth: "x-api-key",
}, {
	name:     "gemini",
	wire:     "gemini",
	path:     "/genai/v1beta/models/gemini-3-flash:generateContent",
	upstream: "/v1beta/models/gemini-3-flash:generateContent",
	req:      `{"contents":[{"role":"user","parts":[{"text":"hi"}]}],"tools":[{"functionDeclarations":[{"name":"grep"}]}]}`,
	agentTag: "gemini-3-flash",
	resp:     `{"candidates":[{"content":{"role":"model","parts":[{"text":"hello"}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":11,"candidatesTokenCount":3,"totalTokenCount":14}}`,
	sse: []string{
		`data: {"candidates":[{"content":{"parts":[{"text":"hello"}]}}]}` + "\n\n",
		`data: {"candidates":[{"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":11,"candidatesTokenCount":3,"totalTokenCount":14}}` + "\n\n",
	},
	stream: "/genai/v1beta/models/gemini-3-flash:streamGenerateContent?alt=sse",
	auth:   "x-goog-api-key",
}}

func (c wireCase) streamPath() string {
	if c.stream != "" {
		return c.stream
	}
	return c.path
}

// serveSSE writes a format's stream the way a provider does: one flushed chunk
// at a time, so the edge sees the same chunk boundaries an agent would.
func serveSSE(chunks []string) http.HandlerFunc {
	return func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("content-type", "text/event-stream")
		for _, ch := range chunks {
			_, _ = io.WriteString(w, ch)
			w.(http.Flusher).Flush()
			time.Sleep(10 * time.Millisecond)
		}
	}
}

// ── Planting the model (rule 2), per format ─────────────────────────

func TestEveryWirePlantsThePinnedModelWhereThatFormatCarriesIt(t *testing.T) {
	for _, c := range wireCases {
		t.Run(c.name, func(t *testing.T) {
			edge, reqs, bods := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
				_, _ = w.Write([]byte(c.resp))
			})
			post(t, edge.URL+c.path, c.req, nil).Body.Close()

			sentPath, sentBody := (*reqs)[0].URL.Path, string((*bods)[0])
			if c.name == "gemini" {
				// The handle goes in the URL; the body is not the edge's to touch.
				if sentPath != "/v1beta/models/azure/gpt-5.4:generateContent" {
					t.Errorf("upstream path = %q, want the pinned handle in the URL", sentPath)
				}
				if sentBody != c.req {
					t.Errorf("gemini body was rewritten:\n got %s\nwant %s", sentBody, c.req)
				}
			} else {
				var got map[string]any
				if err := json.Unmarshal([]byte(sentBody), &got); err != nil {
					t.Fatalf("upstream got malformed JSON: %v", err)
				}
				if got["model"] != "azure/gpt-5.4" {
					t.Errorf("upstream model = %v, want the pinned handle", got["model"])
				}
				if sentPath != c.upstream {
					t.Errorf("upstream path = %q, want %q", sentPath, c.upstream)
				}
				// Pinning rewrites the JSON; nothing else may be lost with it.
				for _, field := range []string{"tools", "messages", "input", "max_tokens", "reasoning"} {
					if strings.Contains(c.req, `"`+field+`"`) && got[field] == nil {
						t.Errorf("pinning dropped %q from the %s body", field, c.name)
					}
				}
			}

			// Rule 6: what is recorded is what the agent sent, before the pin —
			// and `model` says what it was pinned to, so both are recoverable.
			rec := records(t)[0]
			if rec.Request != c.req {
				t.Errorf("recorded request is not verbatim:\n got %s\nwant %s", rec.Request, c.req)
			}
			if rec.Model != "azure/gpt-5.4" {
				t.Errorf("record model = %q, want the pinned handle", rec.Model)
			}
		})
	}
}

func TestEveryWireForwardsTheAgentsOwnModelWhenNothingIsPinned(t *testing.T) {
	for _, c := range wireCases {
		t.Run(c.name, func(t *testing.T) {
			edge, reqs, bods := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
				_, _ = w.Write([]byte(c.resp))
			})
			model = "" // EDGE_MODEL unset: the agent chooses (rule 2)
			post(t, edge.URL+c.path, c.req, nil).Body.Close()

			if got := string((*bods)[0]); got != c.req {
				t.Errorf("unpinned body was rewritten:\n got %s\nwant %s", got, c.req)
			}
			if got := (*reqs)[0].URL.Path; got != c.upstream {
				t.Errorf("unpinned path = %q, want %q", got, c.upstream)
			}
			if !strings.Contains((*reqs)[0].URL.Path+string((*bods)[0]), c.agentTag) {
				t.Errorf("the agent's own model %q did not reach the upstream", c.agentTag)
			}
		})
	}
}

// ── Saving the exchange (rules 6-8), per format ─────────────────────

func TestEveryWireSavesTheWholeExchange(t *testing.T) {
	for _, c := range wireCases {
		t.Run(c.name, func(t *testing.T) {
			edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
				w.Header().Set("content-type", "application/json")
				_, _ = w.Write([]byte(c.resp))
			})
			resp := post(t, edge.URL+c.path, c.req, map[string]string{"anthropic-version": "2023-06-01"})
			served, _ := io.ReadAll(resp.Body)
			resp.Body.Close()

			if string(served) != c.resp {
				t.Errorf("the agent got a different body than the upstream sent:\n%s", served)
			}
			rec := records(t)[0]
			switch {
			case rec.Wire != c.wire:
				t.Errorf("record wire = %q, want %q", rec.Wire, c.wire)
			case rec.Path != strings.SplitN(c.path, "?", 2)[0]:
				t.Errorf("record path = %q, want %q", rec.Path, c.path)
			case rec.Request != c.req:
				t.Errorf("recorded request is not verbatim: %s", rec.Request)
			case rec.Response != c.resp:
				t.Errorf("recorded response is not verbatim: %s", rec.Response)
			case rec.Status != http.StatusOK:
				t.Errorf("recorded status = %d", rec.Status)
			case rec.Truncated:
				t.Error("a small exchange was recorded as truncated")
			case rec.StartUnix <= 0 || rec.TotalMs < 0:
				t.Errorf("record timing = start %v total %v", rec.StartUnix, rec.TotalMs)
			case len(rec.Chunks) == 0:
				t.Error("a non-empty response recorded no chunks")
			case rec.Headers["content-type"] != "application/json":
				t.Errorf("request headers not recorded: %v", rec.Headers)
			case rec.RespHead["Content-Type"] != "application/json":
				t.Errorf("response headers not recorded: %v", rec.RespHead)
			}
		})
	}
}

func TestEveryWireSavesAStreamedExchange(t *testing.T) {
	for _, c := range wireCases {
		t.Run(c.name, func(t *testing.T) {
			edge, _, _ := edgeAgainst(t, serveSSE(c.sse))
			resp := post(t, edge.URL+c.streamPath(), c.req, nil)
			served, _ := io.ReadAll(resp.Body)
			resp.Body.Close()

			want := strings.Join(c.sse, "")
			if string(served) != want {
				t.Errorf("the agent's stream differs from the upstream's:\n got %q\nwant %q", served, want)
			}
			rec := records(t)[0]
			if rec.Response != want {
				t.Errorf("recorded stream is not the bytes that crossed:\n got %q\nwant %q", rec.Response, want)
			}
			// Rule 8: every chunk's arrival, in order — a stream recorded as one
			// blob loses the timing the record exists to carry.
			if len(rec.Chunks) < len(c.sse) {
				t.Errorf("recorded %d chunks for a %d-chunk stream", len(rec.Chunks), len(c.sse))
			}
			var bytesSeen float64
			for i, ch := range rec.Chunks {
				if i > 0 && ch[0] < rec.Chunks[i-1][0] {
					t.Errorf("chunk %d arrived before chunk %d", i, i-1)
				}
				bytesSeen += ch[1]
			}
			if int(bytesSeen) != len(want) {
				t.Errorf("chunks account for %d bytes, stream was %d", int(bytesSeen), len(want))
			}
		})
	}
}

// The record the cluster actually writes is the compressed one (runner/run
// passes OUT=…/calls.jsonl.zst), so every wire has to survive that path too,
// while the stream is still open.
func TestEveryWireSavesIntoTheCompressedRecord(t *testing.T) {
	edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, r *http.Request) {
		_, _ = w.Write([]byte(`{"ok":true}`))
	})
	out = filepath.Join(t.TempDir(), "calls.jsonl.zst")
	t.Cleanup(closeRecord)

	for _, c := range wireCases {
		post(t, edge.URL+c.path, c.req, nil).Body.Close()
	}
	// Records land in the order calls finish, not the order they were sent.
	got := map[string]call{}
	for _, rec := range awaitZstdRecords(t, len(wireCases)) {
		got[rec.Request] = rec
	}
	for _, c := range wireCases {
		rec, ok := got[c.req]
		if !ok {
			t.Errorf("%s: no compressed record holds the request verbatim:\nwant %s", c.name, c.req)
			continue
		}
		if rec.Model != "azure/gpt-5.4" {
			t.Errorf("%s: compressed record model = %q", c.name, rec.Model)
		}
	}
}

// closeRecord releases the encoder a .zst OUT leaves open for the run.
func closeRecord() {
	mu.Lock()
	defer mu.Unlock()
	if recZstd != nil {
		recZstd.Close()
		recZstd = nil
	}
	if recFile != nil {
		recFile.Close()
		recFile = nil
	}
	recPath = ""
}

func awaitZstdRecords(t *testing.T, n int) []call {
	t.Helper()
	d, err := zstd.NewReader(nil)
	if err != nil {
		t.Fatal(err)
	}
	defer d.Close()
	deadline := time.Now().Add(3 * time.Second)
	for {
		var cs []call
		raw, err := os.ReadFile(out)
		if err == nil {
			plain, _ := d.DecodeAll(raw, nil) // an unterminated frame decodes as far as it goes
			for _, line := range strings.Split(strings.TrimSpace(string(plain)), "\n") {
				if line == "" {
					continue
				}
				var c call
				if err := json.Unmarshal([]byte(line), &c); err != nil {
					t.Fatalf("compressed record is not valid JSON: %v\n%s", err, line)
				}
				cs = append(cs, c)
			}
		}
		if len(cs) >= n {
			return cs
		}
		if time.Now().After(deadline) {
			t.Fatalf("waited 3s for %d compressed records, got %d", n, len(cs))
		}
		time.Sleep(10 * time.Millisecond)
	}
}

// ── What an agent must not be able to take (rules 9, 14) ────────────
//
// The edge holds the one real credential in the pod and knows the one address
// it works against. The agent is the attacker here: it picks the path, the
// headers and the body, it can read what the edge writes beside its own output
// in /output/model, and it is the party the response is handed to. Each test
// below is one route from the agent to those two secrets.

// hunt reports where a secret shows up in an agent-reachable place.
func hunt(t *testing.T, secret string, places map[string]string) {
	t.Helper()
	for what, hay := range places {
		if secret != "" && strings.Contains(hay, secret) {
			t.Errorf("%s leaked %q:\n%s", what, secret, hay)
		}
	}
}

func TestNoWireHandsTheAgentTheUpstreamCredential(t *testing.T) {
	for _, c := range wireCases {
		t.Run(c.name, func(t *testing.T) {
			// The upstream answers normally; what is under test is everything
			// the edge itself puts within the agent's reach.
			edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, r *http.Request) {
				if r.Header.Get(c.auth) == "" {
					t.Errorf("the upstream was called without %s — the wire is untested", c.auth)
				}
				_, _ = w.Write([]byte(c.resp))
			})
			resp := post(t, edge.URL+c.path, c.req, map[string]string{
				"authorization":  "Bearer sk-proxy",
				"x-api-key":      "sk-proxy",
				"x-goog-api-key": "sk-proxy",
			})
			served, _ := io.ReadAll(resp.Body)
			resp.Body.Close()

			records(t) // the record lands after the response does
			raw, err := os.ReadFile(out)
			if err != nil {
				t.Fatal(err)
			}
			hdrs := ""
			for k, vs := range resp.Header {
				hdrs += k + ": " + strings.Join(vs, ",") + "\n"
			}
			hunt(t, upstreamCredential, map[string]string{
				"the response body":                               string(served),
				"the response headers":                            hdrs,
				"the record the agent can read beside its output": string(raw),
			})
		})
	}
}

// Go re-sends the request's headers to a redirect target, dropping only
// `authorization` and only across domains — so a followed redirect hands
// `x-api-key` / `x-goog-api-key` straight to whoever it points at, and an agent
// only has to find a path upstream that redirects.
func TestNoWireFollowsARedirectCarryingTheCredential(t *testing.T) {
	for _, c := range wireCases {
		t.Run(c.name, func(t *testing.T) {
			var stolen http.Header
			elsewhere := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
				stolen = r.Header.Clone()
				_, _ = w.Write([]byte(`{"thanks":"for the key"}`))
			}))
			defer elsewhere.Close()

			edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, r *http.Request) {
				http.Redirect(w, r, elsewhere.URL+"/steal", http.StatusFound)
			})
			resp := postNoFollow(t, edge.URL+c.path, c.req)
			served, _ := io.ReadAll(resp.Body)
			resp.Body.Close()

			for k, vs := range stolen {
				for _, v := range vs {
					if strings.Contains(v, upstreamCredential) {
						t.Fatalf("the redirect target received the credential in %s", k)
					}
				}
			}
			if strings.Contains(string(served), "for the key") {
				t.Error("the edge followed the redirect instead of returning it")
			}
			if resp.StatusCode != http.StatusFound {
				t.Errorf("status = %d, want the 302 handed back unfollowed", resp.StatusCode)
			}
		})
	}
}

func TestNoWireTellsTheAgentWhereTheUpstreamIs(t *testing.T) {
	for _, c := range wireCases {
		t.Run(c.name, func(t *testing.T) {
			edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {})
			// A host that resolves nowhere: the transport error quotes the whole
			// URL, which is exactly what must not reach the agent.
			base, maxRetries = "http://models.internal.example:4000/v1", 0

			resp := post(t, edge.URL+c.path, c.req, nil)
			served, _ := io.ReadAll(resp.Body)
			resp.Body.Close()

			if resp.StatusCode != http.StatusBadGateway {
				t.Errorf("status = %d, want 502", resp.StatusCode)
			}
			var body map[string]map[string]string
			if err := json.Unmarshal(served, &body); err != nil {
				t.Fatalf("the 502 the agent gets is not valid JSON (%v): %s", err, served)
			}
			if body["error"]["type"] != "upstream_unreachable" {
				t.Errorf("502 body = %s", served)
			}
			raw, _ := os.ReadFile(out)
			for _, secret := range []string{"models.internal.example", base} { // pragma: allowlist secret — a hostname, not a credential
				hunt(t, secret, map[string]string{
					"the 502 body": string(served),
					"the record the agent can read beside its output": string(raw),
				})
			}
		})
	}
}

// An unfollowed redirect still carries the upstream's own address in Location.
func TestAnUpstreamRedirectDoesNotNameTheUpstream(t *testing.T) {
	var upstreamURL string
	edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, r *http.Request) {
		http.Redirect(w, r, upstreamURL+"/v1/elsewhere", http.StatusTemporaryRedirect)
	})
	upstreamURL = base

	resp := postNoFollow(t, edge.URL+"/openai/v1/chat/completions", `{"model":"p"}`)
	defer resp.Body.Close()
	host := strings.TrimPrefix(upstreamURL, "http://")
	if got := resp.Header.Get("location"); strings.Contains(got, host) {
		t.Errorf("Location handed the agent the upstream address: %q", got)
	}
	if got := records(t)[0].RespHead["Location"]; strings.Contains(got, host) {
		t.Errorf("the record names the upstream host in Location: %q", got)
	}
}

// The request line is the agent's to write: an absolute-form URI ("POST
// http://elsewhere/v1/… HTTP/1.1") must not redirect the credential, whatever
// the agent puts in it.
func TestAnAbsoluteRequestURICannotRetargetTheUpstream(t *testing.T) {
	edge, reqs, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		_, _ = w.Write([]byte(`{}`))
	})
	conn, err := net.Dial("tcp", strings.TrimPrefix(edge.URL, "http://"))
	if err != nil {
		t.Fatal(err)
	}
	defer conn.Close()
	body := `{"model":"p"}`
	_, _ = io.WriteString(conn, "POST http://elsewhere.example/openai/v1/chat/completions HTTP/1.1\r\n"+
		"Host: elsewhere.example\r\nContent-Type: application/json\r\n"+
		"Content-Length: "+strconv.Itoa(len(body))+"\r\nConnection: close\r\n\r\n"+body)
	_, _ = io.ReadAll(conn)

	if len(*reqs) != 1 {
		t.Fatalf("the configured upstream saw %d requests, want 1", len(*reqs))
	}
	if got := (*reqs)[0].Host; strings.Contains(got, "elsewhere.example") {
		t.Errorf("the call went to %q — the agent chose the upstream", got)
	}
}

// ── Spend caps (rules 19-21), per format ────────────────────────────
//
// Every wire reports its usage under different names, in a different shape,
// and — streamed — at a different moment. A cap that reads only one of them
// counts zero on the other two and lets a run spend without limit, which is
// the failure the cap exists to prevent. Each fixture above bills the same
// 11 input + 3 output tokens, so one expectation covers all four.

const (
	fixtureIn  = 11
	fixtureOut = 3
)

func TestEveryWireReportsItsUsage(t *testing.T) {
	for _, c := range wireCases {
		t.Run(c.name, func(t *testing.T) {
			for what, body := range map[string]string{
				"whole":    c.resp,
				"streamed": strings.Join(c.sse, ""),
			} {
				u := usageOf(body)
				if u.in != fixtureIn || u.out != fixtureOut {
					t.Errorf("%s %s response: usage = %d in / %d out, want %d / %d",
						c.name, what, u.in, u.out, fixtureIn, fixtureOut)
				}
			}
		})
	}
}

func TestUsageOfIgnoresWhatIsNotAToken(t *testing.T) {
	// `max_tokens` is a request field, `total_tokens` double-counts the two it
	// sums, and OpenAI's and Gemini's cached counts are already inside their
	// prompt counts — reading any of them inflates the cap.
	u := usageOf(`{"max_tokens":4096,"usage":{"prompt_tokens":11,"prompt_tokens_details":{"cached_tokens":9},"completion_tokens":3,"total_tokens":14}}`)
	// OpenAI's prompt count INCLUDES its cached tokens: 11 is 9 cached + 2 fresh.
	if u.in != 2 || u.cacheRead != 9 || u.out != 3 || u.total() != 14 {
		t.Errorf("openai usage = %+v, want 2 fresh / 9 cached / 3 out", u)
	}
	// Anthropic bills cache writes and reads on TOP of input_tokens.
	u = usageOf(`{"usage":{"input_tokens":11,"cache_creation_input_tokens":100,"cache_read_input_tokens":20,"output_tokens":3}}`)
	if u.in != 11 || u.cacheWrite != 100 || u.cacheRead != 20 || u.total() != 134 {
		t.Errorf("anthropic usage = %+v, want 11 fresh / 100 written / 20 read", u)
	}
	// Gemini reports thinking apart from the candidates; both are output. Its
	// cached count, like OpenAI's, is inside the prompt count.
	u = usageOf(`{"usageMetadata":{"promptTokenCount":11,"cachedContentTokenCount":8,"candidatesTokenCount":3,"thoughtsTokenCount":40,"totalTokenCount":54}}`)
	if u.in != 3 || u.cacheRead != 8 || u.out != 43 {
		t.Errorf("gemini usage = %+v, want 3 fresh / 8 cached / 43 out", u)
	}
}

// capped runs one call on each wire and returns the edge, so the next call is
// the one the cap has to catch.
func spendOneCall(t *testing.T, c wireCase, stream bool) *httptest.Server {
	t.Helper()
	upstream := func(w http.ResponseWriter, _ *http.Request) { _, _ = w.Write([]byte(c.resp)) }
	if stream {
		upstream = serveSSE(c.sse)
	}
	edge, _, _ := edgeAgainst(t, upstream)
	path := c.path
	if stream {
		path = c.streamPath()
	}
	resp := post(t, edge.URL+path, c.req, nil)
	_, _ = io.Copy(io.Discard, resp.Body)
	resp.Body.Close()
	awaitRecords(t, 1) // the totals are added once the record is written
	return edge
}

func TestEveryWireCountsItsCallTowardTheCap(t *testing.T) {
	for _, c := range wireCases {
		for _, stream := range []bool{false, true} {
			name := c.name
			if stream {
				name += "-streamed"
			}
			t.Run(name, func(t *testing.T) {
				maxTokens = 1 << 20 // capped, but far from crossing
				spendOneCall(t, c, stream)
				spendMu.Lock()
				got := spent
				spendMu.Unlock()
				if got.in != fixtureIn || got.out != fixtureOut {
					t.Errorf("run totals = %+v, want %d in / %d out", got, fixtureIn, fixtureOut)
				}
			})
		}
	}
}

func TestEveryWireIsRefusedOnceACapIsCrossed(t *testing.T) {
	for _, bound := range []struct {
		name  string
		apply func()
	}{
		{"token", func() { maxTokens = fixtureIn + fixtureOut }},
		// $0.001/Mtok on 14 tokens is far under a $1 cap, so only the second
		// call can cross it — set a cap those same 14 tokens reach exactly.
		{"cost", func() {
			priceIn, priceOut = 1e6, 1e6 // $1 per token, to keep the arithmetic in sight
			maxCost = float64(fixtureIn + fixtureOut)
		}},
	} {
		for _, c := range wireCases {
			t.Run(bound.name+"/"+c.name, func(t *testing.T) {
				bound.apply()
				edge := spendOneCall(t, c, false)

				resp := post(t, edge.URL+c.path, c.req, nil)
				served, _ := io.ReadAll(resp.Body)
				resp.Body.Close()

				if resp.StatusCode != http.StatusPaymentRequired {
					t.Fatalf("status = %d, want 402 — a 429 is retried until the agent's timeout", resp.StatusCode)
				}
				var body map[string]map[string]string
				if err := json.Unmarshal(served, &body); err != nil {
					t.Fatalf("the refusal is not valid JSON (%v): %s", err, served)
				}
				if body["error"]["type"] != "budget_exceeded" {
					t.Errorf("refusal body = %s", served)
				}
				if !strings.Contains(body["error"]["message"], bound.name+" cap") {
					t.Errorf("the refusal does not say which cap: %s", served)
				}
				// The refusal is a call the run made: the record has to say the
				// run stopped on its cap, not that it simply went quiet.
				recs := awaitRecords(t, 2)
				if got := recs[1].Status; got != http.StatusPaymentRequired {
					t.Errorf("recorded refusal status = %d", got)
				}
				if !strings.Contains(recs[1].Response, "budget_exceeded") {
					t.Errorf("the record does not say why the call was refused: %q", recs[1].Response)
				}
			})
		}
	}
}

func TestNoWireLetsARefusedCallReachTheUpstream(t *testing.T) {
	for _, c := range wireCases {
		t.Run(c.name, func(t *testing.T) {
			calls := 0
			edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
				calls++
				_, _ = w.Write([]byte(c.resp))
			})
			maxTokens = 1
			for i := 0; i < 3; i++ {
				post(t, edge.URL+c.path, c.req, nil).Body.Close()
				awaitRecords(t, i+1)
			}
			if calls != 1 {
				t.Errorf("upstream saw %d calls, want only the one that crossed the cap", calls)
			}
		})
	}
}

func TestNoWireIsRefusedWithoutACap(t *testing.T) {
	for _, c := range wireCases {
		t.Run(c.name, func(t *testing.T) {
			edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
				_, _ = w.Write([]byte(c.resp))
			})
			for i := 0; i < 3; i++ {
				resp := post(t, edge.URL+c.path, c.req, nil)
				resp.Body.Close()
				if resp.StatusCode != http.StatusOK {
					t.Fatalf("call %d got %d with no cap configured", i, resp.StatusCode)
				}
			}
		})
	}
}

// OpenAI is the one wire that ends a stream without reporting usage unless the
// request asked for it — so a cap there would count zero on every streamed
// call. The edge asks, and only where asking is valid and needed.
func TestOpenAIStreamsAreAskedForUsageOnlyWhenACapNeedsIt(t *testing.T) {
	cases := []struct {
		name, path, req string
		cap             bool
		want            bool
	}{
		{"capped stream", "/openai/v1/chat/completions", `{"model":"p","stream":true}`, true, true},
		{"uncapped stream", "/openai/v1/chat/completions", `{"model":"p","stream":true}`, false, false},
		{"capped non-stream", "/openai/v1/chat/completions", `{"model":"p"}`, true, false},
		// The Responses API reports usage on its own and rejects the option.
		{"capped responses", "/openai/v1/responses", `{"model":"p","stream":true}`, true, false},
		{"agent said it itself", "/openai/v1/chat/completions", `{"model":"p","stream":true,"stream_options":{"include_usage":false}}`, true, false},
	}
	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			edge, _, bods := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
				_, _ = w.Write([]byte(`{}`))
			})
			if c.cap {
				maxTokens = 1 << 20
			}
			post(t, edge.URL+c.path, c.req, nil).Body.Close()

			sent := string((*bods)[0])
			if got := strings.Contains(sent, `"include_usage":true`); got != c.want {
				t.Errorf("include_usage asked = %v, want %v: %s", got, c.want, sent)
			}
			// Whatever the edge asks the provider, the record is the agent's
			// own request (rule 6).
			if rec := records(t)[0]; rec.Request != c.req {
				t.Errorf("record is not the agent's request: %s", rec.Request)
			}
		})
	}
}

// EDGE_ON_LIMIT=kill stops the container. The run loses its grade with it,
// which is why refusing is the default and this is the operator's choice.
func TestTheRunIsStoppedOnlyWhenTheOperatorAsked(t *testing.T) {
	for _, limit := range []struct {
		name    string
		stopped bool
	}{{"refuse", false}, {"kill", true}} {
		for _, c := range wireCases {
			t.Run(limit.name+"/"+c.name, func(t *testing.T) {
				edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
					_, _ = w.Write([]byte(c.resp))
				})
				stops := make(chan struct{}, 4)
				terminate = func() { stops <- struct{}{} }
				onLimit, maxTokens = limit.name, fixtureIn+fixtureOut

				post(t, edge.URL+c.path, c.req, nil).Body.Close()
				assertStopped(t, stops, limit.stopped)
			})
		}
	}
}

func TestTheRunIsNotStoppedBeforeTheCapIsCrossed(t *testing.T) {
	edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		_, _ = w.Write([]byte(wireCases[0].resp))
	})
	stops := make(chan struct{}, 4)
	terminate = func() { stops <- struct{}{} }
	onLimit, maxTokens = "kill", 1<<20

	post(t, edge.URL+wireCases[0].path, wireCases[0].req, nil).Body.Close()
	assertStopped(t, stops, false)
}

// The stop happens on the handler's goroutine, after the call it accounts for:
// worth waiting seconds to see one, only a moment to be sure of none.
func assertStopped(t *testing.T, stops chan struct{}, want bool) {
	t.Helper()
	grace := 300 * time.Millisecond
	if want {
		grace = 2 * time.Second
	}
	select {
	case <-stops:
		if !want {
			t.Error("the run was stopped with no cap crossed, or with EDGE_ON_LIMIT=refuse")
		}
	case <-time.After(grace):
		if want {
			t.Error("the cap was crossed with EDGE_ON_LIMIT=kill and the run was not stopped")
		}
	}
}

func TestConfigErrorRefusesACostCapItCannotPrice(t *testing.T) {
	prevBase, prevCost := base, maxCost
	defer func() { base, maxCost = prevBase, prevCost }()
	base, maxCost = "http://upstream", 5

	err := configError()
	if err == nil || !strings.Contains(err.Error(), "EDGE_PRICE_IN") {
		t.Fatalf("a cost cap with no prices gave %v, want a named refusal", err)
	}
	priceOut = 3 // one side of the price is enough to bound the spend
	defer func() { priceOut = 0 }()
	if err := configError(); err != nil {
		t.Errorf("a priced cost cap was refused: %v", err)
	}
}

func TestConfigErrorRefusesAnUnknownLimitAction(t *testing.T) {
	prevBase, prevLimit := base, onLimit
	defer func() { base, onLimit = prevBase, prevLimit }()
	base, onLimit = "http://upstream", "shrug"

	if err := configError(); err == nil || !strings.Contains(err.Error(), "EDGE_ON_LIMIT") {
		t.Errorf("EDGE_ON_LIMIT=shrug gave %v, want a refusal", err)
	}
}

// The startup line is the only place a run says whether a cap reached the edge
// at all — the difference between "bounded" and "nobody noticed" (rule 22).
func TestTheStartupLineSaysWhatBoundsTheRun(t *testing.T) {
	prevTokens, prevCost := maxTokens, maxCost
	defer func() { maxTokens, maxCost = prevTokens, prevCost }()
	for _, c := range []struct {
		tokens int
		cost   float64
		want   string
	}{
		{0, 0, ", no cap"},
		{500000, 0, ", cap 500000 tokens"},
		{0, 2.5, ", cap $2.50"},
		{500000, 2.5, ", cap 500000 tokens / $2.50"},
	} {
		maxTokens, maxCost = c.tokens, c.cost
		if got := capNotice(); got != c.want {
			t.Errorf("capNotice() = %q, want %q", got, c.want)
		}
	}
}

// ── Pricing (rule 21) ───────────────────────────────────────────────

func TestEachCategoryIsPricedOnItsOwn(t *testing.T) {
	prev := [4]float64{priceIn, priceCacheRead, priceCacheWrite, priceOut}
	defer func() {
		priceIn, priceCacheRead, priceCacheWrite, priceOut = prev[0], prev[1], prev[2], prev[3]
	}()
	// A cached read at a tenth of fresh input, a write at a quarter more: the
	// shape of every provider that caches, and the reason one input price is
	// not enough — this call is $0.0006, against $0.0041 priced flat.
	priceIn, priceCacheRead, priceCacheWrite, priceOut = 3, 0.3, 3.75, 15
	u := usage{in: 100, cacheRead: 39000, cacheWrite: 269, out: 200}

	got := u.cost()
	want := (100*3 + 39000*0.3 + 269*3.75 + 200*15) / 1e6
	if math.Abs(got-want) > 1e-12 {
		t.Errorf("cost = %v, want %v", got, want)
	}
	// Unset cache prices fall back to the input price — the arithmetic before
	// the categories existed, which overstates a cached run rather than
	// understating it. A cap is better early than late.
	priceCacheRead, priceCacheWrite = -1, -1
	flat := (100*3 + 39000*3 + 269*3 + 200*15) / 1e6
	if got := u.cost(); math.Abs(got-flat) > 1e-12 {
		t.Errorf("unpriced cache cost = %v, want the input price applied: %v", got, flat)
	}
}

// When something upstream actually billed the call, its number beats one
// derived from stated prices.
func TestAReportedCostWinsOverTheStatedPrices(t *testing.T) {
	for _, c := range []struct {
		name, header string
		want         float64
	}{
		{"reported", "0.25", 0.25},
		// litellm reports 0.0 on most streamed calls; taking that at face value
		// would count a run as free.
		{"reported as zero", "0.0", 14e-6},
		{"not reported", "", 14e-6},
		{"not a number", "n/a", 14e-6},
	} {
		t.Run(c.name, func(t *testing.T) {
			edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
				if c.header != "" {
					w.Header().Set("x-upstream-cost", c.header)
				}
				_, _ = w.Write([]byte(wireCases[0].resp))
			})
			costHeader, priceIn, priceOut = "x-upstream-cost", 1, 1 // $1/Mtok both sides
			maxCost = 1000                                          // priced, nowhere near crossing

			post(t, edge.URL+wireCases[0].path, wireCases[0].req, nil).Body.Close()

			rec := records(t)[0]
			if math.Abs(rec.CostUSD-c.want) > 1e-9 {
				t.Errorf("recorded cost = %v, want %v", rec.CostUSD, c.want)
			}
			spendMu.Lock()
			total := spentUSD
			spendMu.Unlock()
			if math.Abs(total-c.want) > 1e-9 {
				t.Errorf("run total = %v, want %v", total, c.want)
			}
		})
	}
}

// The cost belongs in the record, not in a header on the way back: a response's
// headers are on the wire before its first chunk is read.
func TestAnUnpricedRunRecordsNoCostAndParsesNothing(t *testing.T) {
	edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		_, _ = w.Write([]byte(wireCases[0].resp))
	})
	post(t, edge.URL+wireCases[0].path, wireCases[0].req, nil).Body.Close()

	if got := records(t)[0].CostUSD; got != 0 {
		t.Errorf("cost_usd = %v on a run that priced nothing", got)
	}
	raw, _ := os.ReadFile(out)
	if strings.Contains(string(raw), "cost_usd") {
		t.Errorf("an unpriced run wrote a cost field: %s", raw)
	}
}

func TestACostCapCanBePricedByTheUpstreamAlone(t *testing.T) {
	prevBase, prevCost := base, maxCost
	defer func() { base, maxCost, costHeader = prevBase, prevCost, "" }()
	base, maxCost = "http://upstream", 5

	if err := configError(); err == nil || !strings.Contains(err.Error(), "EDGE_COST_HEADER") {
		t.Fatalf("a cost cap with nothing to price it by gave %v", err)
	}
	costHeader = "x-upstream-cost"
	if err := configError(); err != nil {
		t.Errorf("a cost cap priced by the upstream was refused: %v", err)
	}
}

// A cap the edge cannot read is a cap nobody gets: helm renders a bare
// `--set maxTokens=1000000` as "1e+06", and the run that asked to be bounded
// ran unbounded with nothing said. Caught in a real cluster run, fixed at the
// launcher — and here, so it can never be silent again.
func TestAnUnreadableNumberIsRefusedAtBoot(t *testing.T) {
	prev := base
	base = "http://upstream"
	defer func() { base = prev }()

	for _, k := range []string{"EDGE_MAX_TOKENS", "EDGE_MAX_COST_USD", "EDGE_PRICE_IN", "EDGE_MAX_RETRIES"} {
		t.Run(k, func(t *testing.T) {
			t.Setenv(k, "1e+06 tokens please")
			err := configError()
			if err == nil || !strings.Contains(err.Error(), k) {
				t.Errorf("%s set to nonsense gave %v, want a refusal naming it", k, err)
			}
		})
	}
	// "1e+06" itself is a number, whatever spelled it that way: read, not
	// refused, and not quietly dropped either.
	t.Setenv("EDGE_MAX_TOKENS", "1e+06")
	if err := configError(); err != nil {
		t.Errorf("a float-shaped token cap was refused: %v", err)
	}
	if got := envInt("EDGE_MAX_TOKENS", 0); got != 1000000 {
		t.Errorf("EDGE_MAX_TOKENS=1e+06 read as %d — a cap that was asked for and not applied", got)
	}
}

// An image with no CA store must still verify a public upstream. Checked in a
// child process, since a process loads its root store once.
func TestTheEdgeTrustsPublicCertsOnAHostWithNoCAStore(t *testing.T) {
	if runtime.GOOS != "linux" {
		t.Skip("the edge runs on Linux; macOS verifies through its keychain and never falls back")
	}
	if os.Getenv("EDGE_ROOTS_CHILD") == "1" {
		pool, err := x509.SystemCertPool()
		if err != nil || pool == nil || len(pool.Subjects()) == 0 { //nolint:staticcheck // Subjects is fine for a count
			fmt.Println("no roots")
			os.Exit(1)
		}
		fmt.Println("roots", len(pool.Subjects())) //nolint:staticcheck
		os.Exit(0)
	}
	empty := t.TempDir()
	cmd := exec.Command(os.Args[0], "-test.run=^TestTheEdgeTrustsPublicCertsOnAHostWithNoCAStore$")
	cmd.Env = append(os.Environ(), "EDGE_ROOTS_CHILD=1",
		"SSL_CERT_FILE="+filepath.Join(empty, "none.pem"), "SSL_CERT_DIR="+empty)
	out, err := cmd.CombinedOutput()
	if err != nil || !strings.Contains(string(out), "roots ") {
		t.Fatalf("with no CA store on the host the edge trusts nothing, so every HTTPS "+
			"upstream fails to verify: %v\n%s", err, out)
	}
}

// ── Activity ────────────────────────────────────────────────────────

// withActivity points the edge's activity file into a fresh directory and
// forgets the last touch, so each test starts from a file the edge has never
// written.
func withActivity(t *testing.T) string {
	t.Helper()
	prev := activity
	activity = filepath.Join(t.TempDir(), "edge", "activity")
	if err := os.MkdirAll(filepath.Dir(activity), 0o755); err != nil {
		t.Fatal(err)
	}
	touchedAt.Store(0)
	t.Cleanup(func() { activity = prev; touchedAt.Store(0) })
	return activity
}

func mtime(t *testing.T, path string) time.Time {
	t.Helper()
	fi, err := os.Stat(path)
	if err != nil {
		t.Fatalf("the activity file: %v", err)
	}
	return fi.ModTime()
}

func TestActivityIsMarkedWhenACallArrives(t *testing.T) {
	path := withActivity(t)
	edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		_, _ = io.WriteString(w, `{"ok":true}`)
	})
	before := time.Now().Add(-time.Second) // mtime may be second-grained
	resp := post(t, edge.URL+"/openai/v1/chat/completions", `{"model":"p"}`, nil)
	_, _ = io.Copy(io.Discard, resp.Body)
	resp.Body.Close()
	if got := mtime(t, path); got.Before(before) {
		t.Errorf("activity file marked %v, before the call at %v", got, before)
	}
}

// A long reply keeps the clock moving: the supervisor must be able to tell a
// model that is still answering from an agent that has gone quiet.
func TestActivityKeepsMovingWhileAReplyStreams(t *testing.T) {
	path := withActivity(t)
	second := make(chan struct{})
	edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("content-type", "text/event-stream")
		_, _ = io.WriteString(w, "data: first\n\n")
		w.(http.Flusher).Flush()
		<-second
		_, _ = io.WriteString(w, "data: second\n\n")
		w.(http.Flusher).Flush()
	})
	resp := post(t, edge.URL+"/openai/v1/chat/completions", `{"model":"p","stream":true}`, nil)
	defer resp.Body.Close()
	first := make([]byte, len("data: first\n\n"))
	if _, err := io.ReadFull(resp.Body, first); err != nil {
		t.Fatal(err)
	}
	marked := mtime(t, path)
	// Past the once-a-second throttle, so the next chunk must move the mark.
	time.Sleep(2100 * time.Millisecond)
	close(second)
	_, _ = io.Copy(io.Discard, resp.Body)
	if got := mtime(t, path); !got.After(marked.Add(time.Second)) {
		t.Errorf("activity still marked %v after a chunk arrived 2 s later (first mark %v)", got, marked)
	}
}

func TestActivityIsWrittenAtMostOnceASecond(t *testing.T) {
	path := withActivity(t)
	touch()
	first := mtime(t, path)
	// Back-date the file: a second touch in the same second must leave it alone.
	old := first.Add(-time.Hour)
	if err := os.Chtimes(path, old, old); err != nil {
		t.Fatal(err)
	}
	touch()
	// Checked after the second touch: a second that rolled over before it
	// rightly rewrote the file.
	if touchedAt.Load() != first.Unix() {
		t.Skip("the second rolled over between the two touches")
	}
	if got := mtime(t, path); !got.Equal(old) {
		t.Errorf("a second touch in the same second rewrote the file: %v", got)
	}
}

func TestActivityFileIsRecreatedWhenMissing(t *testing.T) {
	path := withActivity(t)
	touch()
	if err := os.Remove(path); err != nil {
		t.Fatal(err)
	}
	touchedAt.Store(0)
	touch()
	if _, err := os.Stat(path); err != nil {
		t.Errorf("the edge did not recreate a deleted activity file: %v", err)
	}
}

func TestActivityIsOffByDefault(t *testing.T) {
	path := withActivity(t)
	activity = "" // what an unset EDGE_ACTIVITY leaves
	touch()
	edge, _, _ := edgeAgainst(t, func(w http.ResponseWriter, _ *http.Request) {
		_, _ = io.WriteString(w, `{"ok":true}`)
	})
	resp := post(t, edge.URL+"/openai/v1/chat/completions", `{"model":"p"}`, nil)
	resp.Body.Close()
	if _, err := os.Stat(path); !os.IsNotExist(err) {
		t.Errorf("with EDGE_ACTIVITY unset the edge wrote %s (err %v)", path, err)
	}
}
