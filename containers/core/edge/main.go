// The edge: the one component every model call crosses (.agents/edge/RULES.md).
//
// Recording (default): pin the model to EDGE_MODEL (rule 2), break DeepSeek's
// image placeholder (breakImageToken), forward on the wire the call arrived on
// (rule 4), stream the response back unbuffered (rule 11), and write the
// exchange as the agent sent it (rules 6-8). The injected upstream credential
// never enters a record (rule 9).
// `cat FILE` writes a record back out as JSON lines (catRecord).
//
// One static binary with no runtime dependency (rule 15): the same file is a
// scratch image and a process inside every eval image. Stdlib apart from
// x/crypto's fallback roots and klauspost/compress, both pure Go — it links statically and costs 256 KB on
// a 6.4 MB binary, for a record that compresses ~138x instead of gzip's ~4x.
package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"log"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"syscall"
	"time"

	"github.com/klauspost/compress/zstd"
	// Public roots for an image with no CA store (terminal-bench ships none);
	// a host with its own keeps using them (rule 15).
	_ "golang.org/x/crypto/x509roots/fallback"
)

// One recorded call. Headers exclude every credential-bearing one, so rule 9
// holds by construction rather than by redaction. The request is stored once,
// as the agent sent it (rule 6). What went upstream is that request with the
// model pinned to `Model`, usage asked for on a capped stream, and the image
// placeholder broken (breakImageToken): the record and the configuration say it.
type call struct {
	Path      string            `json:"path"`
	Wire      string            `json:"wire"`
	StartUnix float64           `json:"start_unix"`
	Headers   map[string]string `json:"headers"`
	Request   string            `json:"request"`
	Model     string            `json:"model,omitempty"` // what the model was pinned to
	Status    int               `json:"status"`
	RespHead  map[string]string `json:"resp_headers"`
	Response  string            `json:"response"`
	TotalMs   float64           `json:"total_ms"`
	Chunks    [][2]float64      `json:"chunks"` // [ms since request start, bytes]
	Truncated bool              `json:"truncated,omitempty"`
	Retries   int               `json:"retries,omitempty"`
	// What this call cost, when anything knew: the upstream's own figure if it
	// reported one, else the tokens at the configured prices. The tokens are in
	// the response already — this is the one number that is not.
	CostUSD float64 `json:"cost_usd,omitempty"`
}

var (
	mu sync.Mutex
	// Compression is chosen by the caller, through the name it asks for: an OUT
	// ending .zst is written through ONE encoder held open for the run. Each
	// request repeats the whole conversation, so nearly all of a record is the
	// previous one — a compressor that sees across records shrinks a real
	// trajectory ~138x, where one that restarts per record manages ~7x. Held
	// open, therefore, rather than reopened per call (rule 8 is about what is
	// recorded, not how it is framed). Default stays uncompressed, so nothing
	// that reads this file today has to change until it asks for the .zst name.
	recFile *os.File
	recZstd *zstd.Encoder
	recShut bool   // recFile ends with zstdEnd, cut off before the frame goes on
	recPath string // what recFile was opened for; reopen if OUT is repointed
	out     = envOr("EDGE_OUT", "/output/model/calls.jsonl")
	// 4100, not 4000: a gateway owns 4000, and in k8s it shares this pod's
	// network namespace (edge rule 13).
	listen = envOr("EDGE_LISTEN", ":4100")
	// Every knob is the edge's own (rule 17). A framework with an axis of its
	// own translates into these once, at bring-up; the component has no opinion
	// about what that axis is called.
	model  = os.Getenv("EDGE_MODEL")
	base   = strings.TrimSuffix(os.Getenv("EDGE_API_BASE"), "/")
	apiKey = os.Getenv("EDGE_API_KEY")
	// Some provider front doors authenticate every wire with one custom header
	// (CUSTOM_API_KEY, for example). Empty keeps the wire-native defaults below.
	apiKeyHeader = os.Getenv("EDGE_API_KEY_HEADER")

	// A provider serves its own native paths; a gateway serves the framework's
	// protocol-namespaced ones (gateways rule 5). Declared, never sniffed.
	upstreamIsGateway = os.Getenv("EDGE_UPSTREAM") == "gateway"

	// No client timeout: an agent turn legitimately runs for minutes. Redirects
	// are returned, never followed: Go re-sends the credential to the redirect
	// target (it strips only `authorization`, and only across domains), so one
	// open redirect upstream would hand an agent the key it must never see
	// (rule 14). A proxy has no business chasing them on the caller's behalf.
	client = &http.Client{
		CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
	}

	// Gemini names the model in the URL rather than the body.
	geminiModel = regexp.MustCompile(`/models/[^:/]+(:|$)`)

	// Credentials never reach a record (rule 9); the agent's are placeholders anyway.
	secretHeader = map[string]bool{"authorization": true, "x-api-key": true, "x-goog-api-key": true}
	// A proxy must not forward these (RFC 7230 6.1).
	hopByHop = map[string]bool{
		"connection": true, "keep-alive": true, "proxy-authenticate": true,
		"proxy-authorization": true, "te": true, "trailer": true,
		"transfer-encoding": true, "upgrade": true,
	}

	// Bound how much of one exchange is written to the record. It bounds memory
	// too: until its record is written, each call holds its request two or
	// three times (as received, as forwarded, and in the record) and up to this
	// much of its reply, and the encoded record is larger again. The default is
	// the request limit below, so every request the edge forwards is recorded
	// whole (rule 7) and a replay can resend it: a cut request is not JSON. At
	// 8 MiB, pi's OSWorld requests were cut after about four screenshots, and
	// GLM reasoning streams of up to 11.4 MB lost their usage. A .zst record
	// stays small while its encoder reaches the previous record (see record()).
	maxRecord = envInt("EDGE_MAX_RECORD_BYTES", maxRequest)
	// Bound the request instead of trusting it: pinning the model means parsing
	// the body, so it is held whole. Past this the call is refused rather than
	// forwarded unpinned, which would break model authority (rule 2).
	maxRequest = envInt("EDGE_MAX_REQUEST_BYTES", 64<<20)
	// Transport failures are retried only before any byte reaches the agent.
	maxRetries = envInt("EDGE_MAX_RETRIES", 2)

	// Spend bounds. Zero is no cap, which is the default: a cap the operator
	// did not ask for would end runs nobody budgeted. Tokens are counted from
	// what the provider reports; cost is those tokens at the prices the
	// operator states, since the edge must not infer a provider from the model
	// handle (rule 3) and so cannot know a price on its own.
	maxTokens = envInt("EDGE_MAX_TOKENS", 0)
	maxCost   = envFloat("EDGE_MAX_COST_USD", 0)
	// USD per million tokens, per category, because every wire reports the
	// categories apart and they are billed apart: a cached read is a tenth of
	// fresh input on some providers, a cache write a quarter more. Unset cache
	// prices fall back to the input price — the old arithmetic, which overstates
	// a cached run rather than understating it, and a cap is better early.
	priceIn         = envFloat("EDGE_PRICE_IN", 0)
	priceCacheRead  = envFloat("EDGE_PRICE_CACHE_READ", -1)
	priceCacheWrite = envFloat("EDGE_PRICE_CACHE_WRITE", -1)
	priceOut        = envFloat("EDGE_PRICE_OUT", 0)
	// A response header carrying what the upstream charged for that call, when
	// something upstream knows better than a stated price. Named rather than
	// sniffed: which header, if any, is the operator's to say.
	costHeader = os.Getenv("EDGE_COST_HEADER")
	onLimit    = envOr("EDGE_ON_LIMIT", "refuse")

	// A file whose modification time is the last moment a call moved: one
	// arriving, or a chunk of a reply reaching the agent. Whoever supervises the
	// agent reads it to tell a long reply, which keeps touching it, from an agent
	// that has gone quiet. Empty is off; the edge only keeps the time, and what
	// counts as too quiet is the supervisor's to say.
	activity = os.Getenv("EDGE_ACTIVITY")
)

func envOr(k, d string) string {
	if v := os.Getenv(k); v != "" {
		return v
	}
	return d
}

func envFloat(k string, d float64) float64 {
	if v, err := strconv.ParseFloat(os.Getenv(k), 64); err == nil && v >= 0 {
		return v
	}
	return d // -1 from a caller means "unset", which is not the same as free
}

// Float-shaped too: a templating layer between the operator and here may have
// turned 1000000 into "1e+06", and a cap silently ignored is worse than a cap
// read from an ugly spelling. configError refuses what neither form can read.
func envInt(k string, d int) int {
	if v, err := strconv.ParseFloat(os.Getenv(k), 64); err == nil && v >= 0 {
		return int(v)
	}
	return d
}

func isSecretHeader(lower string) bool {
	return secretHeader[lower] || apiKeyHeader != "" && strings.EqualFold(lower, apiKeyHeader)
}

func skipRequestHeader(lower string) bool {
	return isSecretHeader(lower) || hopByHop[lower] || lower == "content-length" || lower == "host"
}

func skipResponseHeader(lower string) bool {
	return isSecretHeader(lower) || hopByHop[lower]
}

// validHeaderName is RFC 9110's field-name = token. Kept here instead of
// adding a dependency to a static binary for one small predicate.
func validHeaderName(name string) bool {
	if name == "" {
		return false
	}
	for i := 0; i < len(name); i++ {
		c := name[i]
		if c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || c >= '0' && c <= '9' {
			continue
		}
		switch c {
		case '!', '#', '$', '%', '&', '\'', '*', '+', '-', '.', '^', '_', '`', '|', '~':
			continue
		}
		return false
	}
	return true
}

func msSince(t time.Time) float64 { return float64(time.Since(t).Microseconds()) / 1000 }

// relativeToUpstream rewrites a redirect that points back at the upstream into
// a relative one, the way any reverse proxy does: the agent is sent back
// through the edge instead of being handed the address behind it. A redirect
// somewhere else is the upstream's business and passes through untouched.
func relativeToUpstream(loc string) string {
	u, err := url.Parse(loc)
	if err != nil || u.Host == "" {
		return loc
	}
	if b, err := url.Parse(base); err == nil && strings.EqualFold(u.Host, b.Host) {
		return u.RequestURI()
	}
	return loc
}

// hideUpstream removes the upstream address from anything an agent can reach:
// the error bodies it is served, and the record and log it can read beside its
// own output (rule 18). The address is the other half of the credential: an
// agent with both can call the provider directly, off the record. Go's
// transport errors quote the whole URL, so the base and its bare host both go.
func hideUpstream(s string) string {
	s = strings.ReplaceAll(s, base, "upstream")
	if u, err := url.Parse(base); err == nil && u.Hostname() != "" {
		s = strings.ReplaceAll(s, u.Host, "upstream")
		s = strings.ReplaceAll(s, u.Hostname(), "upstream")
	}
	return s
}

// wireFor maps an inbound path onto its protocol namespace, returning the
// wire and the path with the namespace stripped.
func wireFor(path string) (string, string) {
	// The namespace matches with or without a trailing path: an SDK pointed at
	// .../anthropic probes the bare prefix, and answering that on the wrong
	// wire would send the wrong auth header.
	for _, ns := range []struct{ prefix, wire string }{
		{"/anthropic", "anthropic"},
		{"/genai", "gemini"},
		{"/openai", "openai"},
	} {
		if path == ns.prefix {
			return ns.wire, "/"
		}
		if strings.HasPrefix(path, ns.prefix+"/") {
			return ns.wire, strings.TrimPrefix(path, ns.prefix)
		}
	}
	return "openai", path
}

// upstreamPathFor keeps the protocol namespace when a gateway is behind the
// edge and strips it when a provider is, since only the gateway serves it.
func upstreamPathFor(inbound, stripped string) string {
	if upstreamIsGateway {
		return inbound
	}
	return stripped
}

// pin replaces the model the agent named with the configured handle. The field is
// top-level JSON on every body-carrying wire, so no per-wire knowledge is
// needed — and the handle is never parsed (rule 3).
func pin(body []byte, to string) []byte {
	if to == "" || len(body) == 0 {
		return body
	}
	var m map[string]any
	if err := json.Unmarshal(body, &m); err != nil {
		return body // not JSON we understand: forward untouched
	}
	m["model"] = to
	pinned, err := json.Marshal(m)
	if err != nil {
		return body
	}
	return pinned
}

// pinGemini rewrites the model named in a Gemini URL. The handle goes in
// verbatim, slashes included (rule 3).
func pinGemini(path, to string) string {
	if to == "" {
		return path
	}
	return geminiModel.ReplaceAllString(path, "/models/"+to+"$1")
}

// DeepSeek's image placeholder (its bars are U+FF5C), and what the edge forwards
// in its place.
const (
	imagePlaceholder  = "<\uff5cdeepseek_image\uff5c>"
	brokenPlaceholder = "<\uff5c\u200bdeepseek_image\uff5c>"
)

// breakImageToken puts a zero-width space after the first bar of every DeepSeek
// image placeholder a request's text holds. An upstream serving DeepSeek refuses
// a request whose text holds one, even as plain text, and source that implements
// or tests DeepSeek's image input spells it: an agent that reads such a file
// sends it back on its next call, and the run fails for a reason that is not the
// model's. Every model, not only DeepSeek, since the edge cannot tell which
// handle is DeepSeek (rule 3). So every model reads the placeholder with the
// space in it, and one that copies it into an exact-match edit or new code can
// miss the text or write the placeholder wrong.
//
// The body is decoded first, so the placeholder is found however the agent's
// encoder spelled it, and a body without one goes out as it came.
func breakImageToken(body []byte) []byte {
	if !bytes.Contains(body, []byte("deepseek_image")) {
		return body // no encoder escapes letters, so most bodies stop here
	}
	v, ok := decodeOne(body)
	if !ok {
		return body
	}
	if v, broke := breakStrings(v); broke {
		if broken, err := json.Marshal(v); err == nil {
			return broken
		}
	}
	return body
}

// decodeOne reads b as exactly one JSON value, numbers kept as written. Anything
// after the value makes it not one, and such a body goes out as it came, as pin
// sends it.
func decodeOne(b []byte) (any, bool) {
	d := json.NewDecoder(bytes.NewReader(b))
	d.UseNumber()
	var v any
	if d.Decode(&v) != nil {
		return nil, false
	}
	_, err := d.Token()
	return v, err == io.EOF
}

// breakStrings breaks the placeholder in every string v holds, and reports
// whether it broke one. Two places are not plain text:
//   - a tool call's `arguments` are JSON in a string, which a DeepSeek prompt
//     encoder decodes (twice, if they were encoded twice) and renders, so the
//     placeholder is broken in what they decode to;
//   - an Anthropic thinking block is signed over its text, and the upstream
//     refuses one that comes back changed, so it is left as it was.
func breakStrings(v any) (any, bool) {
	broke := false
	switch t := v.(type) {
	case string:
		s := strings.ReplaceAll(t, imagePlaceholder, brokenPlaceholder)
		return s, s != t
	case map[string]any:
		if sig, _ := t["signature"].(string); t["type"] == "thinking" && sig != "" {
			return t, false
		}
		for k, child := range t {
			var b bool
			if s, isString := child.(string); isString && k == "arguments" {
				t[k], b = breakArguments(s)
			} else {
				t[k], b = breakStrings(child)
			}
			broke = broke || b
		}
	case []any:
		for i, child := range t {
			var b bool
			t[i], b = breakStrings(child)
			broke = broke || b
		}
	}
	return v, broke
}

// breakArguments breaks the placeholder in what a tool call's arguments decode
// to, and encodes them again only if it broke one.
func breakArguments(s string) (any, bool) {
	v, ok := decodeOne([]byte(s))
	if !ok {
		return breakStrings(s)
	}
	var broke bool
	if twice, isString := v.(string); isString {
		v, broke = breakArguments(twice)
	} else {
		v, broke = breakStrings(v)
	}
	if !broke {
		return s, false
	}
	again, err := json.Marshal(v)
	if err != nil {
		return s, false
	}
	return string(again), true
}

// ── Spend (rules 19-21) ─────────────────────────────────────────────

// The run's usage so far, as the providers reported it. Guarded by spendMu,
// not mu: recording a call must never wait on the arithmetic, or vice versa.
var (
	spendMu  sync.Mutex
	spent    usage   // tokens, by category, for the run so far
	spentUSD float64 // what the upstream said those calls cost, where it said
)

// One call's tokens, split the way they are billed. `in` is fresh input only:
// the wires that fold cached tokens into their prompt count have them taken
// back out here, so the four never double-count each other.
type usage struct{ in, cacheRead, cacheWrite, out int }

func (u usage) add(o usage) usage {
	return usage{u.in + o.in, u.cacheRead + o.cacheRead, u.cacheWrite + o.cacheWrite, u.out + o.out}
}

func (u usage) total() int { return u.in + u.cacheRead + u.cacheWrite + u.out }

// priceOr is how an unset cache price falls back to the input price.
func priceOr(p, fallback float64) float64 {
	if p < 0 {
		return fallback
	}
	return p
}

func (u usage) cost() float64 {
	return (float64(u.in)*priceIn +
		float64(u.cacheRead)*priceOr(priceCacheRead, priceIn) +
		float64(u.cacheWrite)*priceOr(priceCacheWrite, priceIn) +
		float64(u.out)*priceOut) / 1e6
}

// The fields each wire reports, grouped by what they mean rather than by who
// sends them — no wire sends another's names, so one table reads all three.
var tokenField = map[string]bool{
	// A prompt count. Anthropic's excludes its cached tokens; OpenAI's and
	// Gemini's include theirs, which is why `inclusiveCache` exists below.
	"prompt_tokens": true, "input_tokens": true, "promptTokenCount": true,
	// Cached input, read back.
	"cache_read_input_tokens": true, "cached_tokens": true, "cachedContentTokenCount": true,
	// Cached input, written. Only Anthropic charges for the write.
	"cache_creation_input_tokens": true,
	// Output. Gemini reports thinking apart from the candidates; the other two
	// fold theirs into the count below.
	"completion_tokens": true, "output_tokens": true,
	"candidatesTokenCount": true, "thoughtsTokenCount": true,
}

// usageOf reads the tokens a response reports, on any wire, streamed or not. It
// takes the LARGEST value seen for each field rather than the last or the sum,
// which is what lets one function serve all three: a whole body reports each
// field once; Anthropic splits input across `message_start` and output across
// `message_delta`; Gemini repeats a running total on every chunk.
func usageOf(body string) usage {
	seen := map[string]int{}
	for _, line := range strings.Split(body, "\n") {
		line = strings.TrimSpace(strings.TrimPrefix(strings.TrimSpace(line), "data:"))
		if !strings.HasPrefix(line, "{") {
			continue
		}
		var v any
		if json.Unmarshal([]byte(line), &v) != nil {
			continue
		}
		walkTokens(v, seen)
	}
	// Largest per field, then combined: repeats of one field across a stream
	// are the same charge restated, while different fields are charges that add
	// up — except a prompt count and the cached tokens inside it, which are the
	// same tokens twice.
	prompt := max(seen["prompt_tokens"], seen["input_tokens"], seen["promptTokenCount"])
	inclusiveCache := seen["cached_tokens"] + seen["cachedContentTokenCount"]
	u := usage{
		in:         max(prompt-inclusiveCache, 0),
		cacheRead:  seen["cache_read_input_tokens"] + inclusiveCache,
		cacheWrite: seen["cache_creation_input_tokens"],
		out: max(seen["completion_tokens"], seen["output_tokens"]) +
			seen["candidatesTokenCount"] + seen["thoughtsTokenCount"],
	}
	return u
}

func walkTokens(v any, seen map[string]int) {
	switch t := v.(type) {
	case map[string]any:
		for k, child := range t {
			if n, ok := child.(float64); ok {
				if tokenField[k] {
					seen[k] = max(seen[k], int(n))
				}
				continue
			}
			walkTokens(child, seen)
		}
	case []any:
		for _, child := range t {
			walkTokens(child, seen)
		}
	}
}

// spend adds one exchange to the run's totals and returns what it cost.
// `charged` is what the upstream said, in USD, or 0 when it said nothing: a
// number from whoever actually billed the call beats one derived from stated
// prices, so it wins where it exists.
//
// There is no cost header on the way back, deliberately: the response's headers
// are already on the wire before its first chunk is read, which is why an
// upstream that reports a cost reports $0 on every streamed call. The record is
// where a number that is only known at the end belongs.
func spend(body string, charged float64) float64 {
	u := usageOf(body)
	cost := charged
	if cost == 0 {
		cost = u.cost()
	}
	spendMu.Lock()
	defer spendMu.Unlock()
	spent = spent.add(u)
	spentUSD += cost
	return cost
}

// chargedFor reads the per-call cost the upstream reported, if the operator
// named a header for it and this response carried a usable one.
func chargedFor(h http.Header) float64 {
	if costHeader == "" {
		return 0
	}
	v, err := strconv.ParseFloat(strings.TrimSpace(h.Get(costHeader)), 64)
	if err != nil || v <= 0 {
		return 0 // absent, unparsable, or a zero that would silently undercount
	}
	return v
}

// overCap reports the cap the run has already crossed, empty while it is under
// both. Checked before a call, never mid-call: the edge bounds what it starts,
// it does not cut a response the agent is already reading.
func overCap() string {
	spendMu.Lock()
	defer spendMu.Unlock()
	if maxTokens > 0 && spent.total() >= maxTokens {
		return fmt.Sprintf("token cap reached: %d of %d", spent.total(), maxTokens)
	}
	if maxCost > 0 && spentUSD >= maxCost {
		return fmt.Sprintf("cost cap reached: $%.4f of $%.2f", spentUSD, maxCost)
	}
	return ""
}

// terminate ends the run when EDGE_ON_LIMIT=kill. PID 1 is the container's
// entrypoint, so this stops the container — the agent, and the grading that
// would have followed it. A seam, so a test can observe the kill without
// taking the test binary down with it.
var terminate = func() {
	if p, err := os.FindProcess(1); err == nil {
		_ = p.Signal(syscall.SIGTERM)
	}
}

// includeUsage asks OpenAI to report usage on a stream it would otherwise end
// silently — the one wire that reports nothing unless asked, and so the one
// where a cap would quietly count zero. Only on chat/completions: the Responses
// API reports usage on its own and rejects the option.
func includeUsage(body []byte, path string) []byte {
	if !strings.HasSuffix(path, "/chat/completions") {
		return body
	}
	var m map[string]any
	if json.Unmarshal(body, &m) != nil {
		return body
	}
	if stream, _ := m["stream"].(bool); !stream {
		return body
	}
	if _, ok := m["stream_options"]; ok {
		return body // the agent stated its own; leave it alone
	}
	m["stream_options"] = map[string]any{"include_usage": true}
	if withUsage, err := json.Marshal(m); err == nil {
		return withUsage
	}
	return body
}

func capped() bool { return maxTokens > 0 || maxCost > 0 }

// priced reports whether this run can put a number on a call at all.
func priced() bool { return priceIn > 0 || priceOut > 0 || costHeader != "" }

// capNotice says what the run is bounded by, for the log line at startup. A cap
// that did not reach the edge is otherwise indistinguishable from no cap until
// the spend nobody bounded shows up on a bill.
func capNotice() string {
	switch {
	case maxTokens > 0 && maxCost > 0:
		return fmt.Sprintf(", cap %d tokens / $%.2f", maxTokens, maxCost)
	case maxTokens > 0:
		return fmt.Sprintf(", cap %d tokens", maxTokens)
	case maxCost > 0:
		return fmt.Sprintf(", cap $%.2f", maxCost)
	}
	return ", no cap"
}

func clip(b []byte) (string, bool) {
	if len(b) > maxRecord {
		return string(b[:maxRecord]), true
	}
	return string(b), false
}

func record(c call) {
	mu.Lock()
	defer mu.Unlock()
	// The record lives beside the other model-service output, in a directory the
	// agent can read but not write (runner/run leaves /output/model root-owned).
	if dir := filepath.Dir(out); dir != "." {
		if err := os.MkdirAll(dir, 0o755); err != nil {
			log.Println("record:", err)
			return
		}
	}
	if recFile == nil || recPath != out {
		if recZstd != nil {
			cutEnd()
			recZstd.Close()
			recZstd = nil
		}
		if recFile != nil {
			recFile.Close()
			recFile = nil
		}
		f, err := os.OpenFile(out, os.O_APPEND|os.O_CREATE|os.O_WRONLY, 0o644)
		if err != nil {
			log.Println("record:", err)
			return
		}
		recFile, recPath, recShut = f, out, false
		lastSync = time.Time{} // a new file is pushed on its first record
		if strings.HasSuffix(out, ".zst") {
			// No checksum: it can only be written at the frame's real end, which
			// this process never reaches.
			//
			// The window has to reach back past a whole record, since the previous
			// record is what this one repeats. At klauspost's default 8 MiB, a record
			// past 8 MiB compressed alone: one OSWorld task's 364 MB of records,
			// each cut at 8 MiB then, took 158 MB, and take 14 MB at 64 MiB. 64 MiB
			// also stays under models/replay's decoder, ruzstd, which refuses
			// windows over 100 MiB.
			// A record that serializes past the window (JSON escaping can make one
			// several times its body) compresses alone, as every record past 8 MiB
			// did before.
			//
			// The level has to find the previous record inside that window, and no
			// level finds it in every record. SpeedBetterCompression indexes every
			// other byte of each match into a table of 512K hashes, two positions
			// each, but not a match that runs to the end of its 128 KiB block. A
			// record of random images repeats the previous one in such matches, so
			// the table keeps the previous record. PNG data repeats short runs,
			// whose matches it does index, and past about 13 MB a record they evict
			// it: one pi OSWorld task's 241 records (2.2 GB) took 582 MB at it, and
			// take 14 MB at SpeedBestCompression. That costs about 70 ms a record at
			// the median against 10 to 15, at most about 0.3 s at either level, up
			// to about 110 MB more memory, and about 30 MB for the tables even in a
			// text-only task.
			//
			// SpeedBestCompression indexes every byte of every match, so it has a
			// limit of its own: with incompressible images (random bytes, as JPEG
			// data looks) it starts losing the previous record past about 40 MiB a
			// record, where SpeedBetterCompression does not. A session of them
			// growing by 2 MiB to 62 MiB took 134 MB against 50 MB, its last record
			// adding 24 MB against 1.7 MB, and up to about 3 s a record. A record
			// with nothing before it to repeat costs about 65 ms a MB against 5, so
			// about 4 s near the request limit. v1.21.0 is the same, and its
			// SpeedUltraCompression does worse on both.
			//
			// The encoder keeps twice the window, allocated at the first record and
			// paid for as it fills. Measured peak RSS at SpeedBetterCompression,
			// against the 8 MiB window and 8 MiB record cap before: 84 against 53 MB
			// at 40 text calls, 297 against 88 MB at 150, and about 1 GB against
			// 550 MB with requests near the limit. Lower-memory mode cut the 150-call
			// increase from 210 MB to 80 MB, but it copies the whole window for every
			// 128 KiB block once the window is full, which made calls near the
			// request limit 2.4x slower.
			enc, err := zstd.NewWriter(f,
				zstd.WithEncoderLevel(zstd.SpeedBestCompression), zstd.WithEncoderCRC(false),
				zstd.WithWindowSize(64<<20))
			if err != nil {
				// Falling through here would write plain JSON under a .zst
				// name — a record nothing downstream can read, and no error to
				// say so. Refuse the file instead, and try again next record.
				log.Println("record:", err)
				f.Close()
				recFile, recPath = nil, ""
				return
			}
			recZstd = enc
		}
	}
	var w io.Writer = recFile
	if recZstd != nil {
		w = recZstd
		cutEnd()
	}
	if err := json.NewEncoder(w).Encode(c); err != nil {
		log.Println("record:", err)
		return
	}
	// There is no graceful shutdown — the pod SIGKILLs this process — so the
	// frame is closed after every record instead: flushed, then ended with an
	// empty last block that the next record cuts off. Any reader, strict ones
	// included, gets a complete file holding every record written so far.
	if recZstd != nil {
		if err := recZstd.Flush(); err != nil {
			log.Println("record:", err)
		} else if _, err := recFile.Write(zstdEnd); err != nil {
			log.Println("record:", err)
		} else {
			recShut = true
		}
	}
	// Flushing reaches the FILE and stops there; /output is s3fs, which uploads a
	// dirty file on fsync or close and never while it sits open and quiet.
	syncRecord()
}

// catRecord writes the records in path to w as JSON lines, decoded when the name
// ends .zst as it is written: `cat` lets a reader in the container, which may
// have no zstd, read a record, live or finished.
func catRecord(path string, w io.Writer) error {
	f, err := os.Open(path)
	if err != nil {
		return err
	}
	defer f.Close()
	var r io.Reader = f
	if strings.HasSuffix(path, ".zst") {
		d, err := zstd.NewReader(f)
		if err != nil {
			return err
		}
		defer d.Close()
		r = d
	}
	_, err = io.Copy(w, r)
	return err
}

// A zstd block header: last block, raw, empty — the end of a frame.
var zstdEnd = []byte{1, 0, 0}

// Caller holds mu.
func cutEnd() {
	if !recShut {
		return
	}
	off, err := recFile.Seek(0, io.SeekEnd)
	if err == nil {
		err = recFile.Truncate(off - int64(len(zstdEnd)))
	}
	if err != nil {
		log.Println("record:", err)
	}
	recShut = false
}

// Not per record: on s3fs an fsync re-uploads the WHOLE object, so an 8MB record
// over 200 calls would push gigabytes. A reader is then one window behind.
const syncEvery = 15 * time.Second

var (
	lastSync time.Time
	syncFile = (*os.File).Sync // a seam: an fsync is otherwise unobservable in a test
)

// Caller holds mu.
func syncRecord() {
	if recFile == nil || time.Since(lastSync) < syncEvery {
		return
	}
	if err := syncFile(recFile); err != nil {
		log.Println("record: sync:", err)
	}
	lastSync = time.Now()
}

// The second the activity file was last touched. A reply can stream hundreds of
// chunks a second, and the time is read in seconds, so it is written once a
// second at most.
var touchedAt atomic.Int64
var activityFailed atomic.Bool

// touch marks the activity file with the current time, creating it if it is
// missing. A failure is logged, not fatal: a run must not stop because its
// supervisor's clock could not be written.
func touch() {
	if activity == "" {
		return
	}
	now := time.Now()
	if old := touchedAt.Load(); old == now.Unix() || !touchedAt.CompareAndSwap(old, now.Unix()) {
		return
	}
	err := os.Chtimes(activity, now, now)
	if errors.Is(err, fs.ErrNotExist) {
		err = os.WriteFile(activity, nil, 0o644)
	}
	// Once: a path that cannot be written stays so, and would log every second.
	if err != nil && activityFailed.CompareAndSwap(false, true) {
		log.Println("activity:", err, "(not logged again)")
	}
}

func handle(w http.ResponseWriter, r *http.Request) {
	start := time.Now()
	wire, path := wireFor(r.URL.Path)

	agentBody, err := io.ReadAll(io.LimitReader(r.Body, int64(maxRequest)+1))
	if err == nil && len(agentBody) > maxRequest {
		http.Error(w, `{"error":{"type":"request_too_large","message":"body exceeds EDGE_MAX_REQUEST_BYTES; the edge must parse it to pin the model"}}`,
			http.StatusRequestEntityTooLarge)
		c := call{
			Path: r.URL.Path, Wire: wire, StartUnix: float64(start.UnixNano()) / 1e9,
			Model: model, Headers: safeHeaders(r.Header), RespHead: map[string]string{},
			Status: http.StatusRequestEntityTooLarge, Truncated: true, TotalMs: msSince(start),
		}
		record(c)
		return
	}

	if crossed := overCap(); capped() && crossed != "" {
		refuse(w, start, wire, r, crossed)
		return
	}

	upstreamBody, upstreamPath := agentBody, upstreamPathFor(r.URL.Path, path)
	if wire == "gemini" {
		upstreamPath = pinGemini(upstreamPath, model)
	} else {
		upstreamBody = pin(agentBody, model)
		if capped() && wire == "openai" {
			upstreamBody = includeUsage(upstreamBody, path)
		}
	}
	upstreamBody = breakImageToken(upstreamBody) // every wire: it is in the text

	c := call{
		Path: r.URL.Path, Wire: wire, StartUnix: float64(start.UnixNano()) / 1e9,
		Model: model, Headers: safeHeaders(r.Header), RespHead: map[string]string{},
	}
	c.Request, c.Truncated = clip(agentBody)

	// Only a call that goes upstream is the agent working (edge rule 23): one
	// refused above, for size or a spent cap, would keep an agent that retries
	// it from ever reading as idle.
	touch()
	resp, retries, err := forward(r, upstreamPath, wire, upstreamBody)
	c.Retries = retries
	if err != nil {
		msg, _ := json.Marshal(hideUpstream(err.Error())) // quoting the error by hand made a body no client could parse
		http.Error(w, `{"error":{"type":"upstream_unreachable","message":`+string(msg)+`}}`, http.StatusBadGateway)
		c.Status, c.TotalMs = http.StatusBadGateway, msSince(start)
		record(c)
		return
	}
	defer resp.Body.Close()

	for k, vs := range resp.Header {
		lower := strings.ToLower(k)
		if skipResponseHeader(lower) {
			continue
		}
		for _, v := range vs {
			if strings.EqualFold(k, "location") {
				v = relativeToUpstream(v)
			}
			w.Header().Add(k, v)
		}
		c.RespHead[k] = w.Header().Get(k)
	}
	w.WriteHeader(resp.StatusCode)
	c.Status = resp.StatusCode

	var body bytes.Buffer
	buf := make([]byte, 32*1024)
	flusher, _ := w.(http.Flusher)
	for {
		n, rerr := resp.Body.Read(buf)
		if n > 0 {
			chunk := buf[:n]
			if body.Len() < maxRecord {
				body.Write(chunk)
			} else {
				c.Truncated = true
			}
			c.Chunks = append(c.Chunks, [2]float64{msSince(start), float64(n)})
			if _, werr := w.Write(chunk); werr != nil {
				break
			}
			// Rule 11: the agent sees each chunk before the next is read.
			if flusher != nil {
				flusher.Flush()
			}
			touch()
		}
		if rerr != nil {
			break
		}
	}

	c.Response = body.String()
	c.TotalMs = msSince(start)
	// Only when something asked for it: reading usage means parsing the whole
	// response, which a run that priced nothing and capped nothing need not pay.
	if capped() || priced() {
		c.CostUSD = spend(c.Response, chargedFor(resp.Header))
	}
	record(c)
	if crossed := overCap(); capped() && crossed != "" {
		log.Println("spend:", crossed)
		if onLimit == "kill" {
			terminate()
		}
	}
}

// refuse answers a call the run can no longer afford. 402, not 429: an SDK
// retries a 429 until the agent's timeout, and there is nothing to wait for.
// The refusal is recorded like any other call, so the record says why the run
// stopped making them.
func refuse(w http.ResponseWriter, start time.Time, wire string, r *http.Request, crossed string) {
	msg, _ := json.Marshal(crossed)
	body := `{"error":{"type":"budget_exceeded","message":` + string(msg) + `}}`
	http.Error(w, body, http.StatusPaymentRequired)
	// Recorded with its body: a bare 402 in the record leaves whoever reads it
	// later — a person, or the dashboard — to guess why the run went quiet.
	record(call{
		Path: r.URL.Path, Wire: wire, StartUnix: float64(start.UnixNano()) / 1e9,
		Model: model, Headers: safeHeaders(r.Header), RespHead: map[string]string{},
		Status: http.StatusPaymentRequired, Response: body, TotalMs: msSince(start),
	})
}

func safeHeaders(h http.Header) map[string]string {
	kept := map[string]string{}
	for k, vs := range h {
		lower := strings.ToLower(k)
		if skipRequestHeader(lower) {
			continue
		}
		kept[lower] = vs[0]
	}
	return kept
}

// forward sends the call upstream, retrying only transport failures — by then
// nothing has reached the agent, so a retry cannot duplicate a served response.
func forward(r *http.Request, path, wire string, body []byte) (*http.Response, int, error) {
	var lastErr error
	for attempt := 0; attempt <= maxRetries; attempt++ {
		if attempt > 0 {
			time.Sleep(time.Duration(attempt) * 250 * time.Millisecond)
		}
		// The query survives the hop: Gemini asks for a stream with ?alt=sse.
		target := base + path
		if r.URL.RawQuery != "" {
			target += "?" + r.URL.RawQuery
		}
		req, err := http.NewRequestWithContext(r.Context(), r.Method, target, bytes.NewReader(body))
		if err != nil {
			return nil, attempt, err
		}
		for k, vs := range r.Header {
			lower := strings.ToLower(k)
			if skipRequestHeader(lower) {
				continue // agent credentials are placeholders; the pin changed the length
			}
			for _, v := range vs {
				req.Header.Add(k, v)
			}
		}
		req.ContentLength = int64(len(body))
		// Rule 12: an explicit target header wins; otherwise the wire names it.
		if apiKeyHeader != "" {
			req.Header.Set(apiKeyHeader, apiKey)
		} else {
			switch wire {
			case "anthropic":
				req.Header.Set("x-api-key", apiKey)
			case "gemini":
				req.Header.Set("x-goog-api-key", apiKey)
			default:
				req.Header.Set("authorization", "Bearer "+apiKey)
			}
		}

		resp, err := client.Do(req)
		if err == nil {
			return resp, attempt, nil
		}
		lastErr = err
		if r.Context().Err() != nil {
			break // the agent gave up; don't keep retrying on its behalf
		}
	}
	return nil, maxRetries, lastErr
}

// probeHealth is the readiness probe's exit code: 0 when the edge answers on
// its own port, 1 otherwise.
func probeHealth(addr string) int {
	resp, err := http.Get("http://127.0.0.1:" + strings.TrimPrefix(addr, ":") + "/health")
	if err != nil {
		return 1
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return 1
	}
	return 0
}

// configError reports why the edge must not start. A stack that asked for
// protocol translation is refused too, but by whoever owns that variable
// (rule 5): it is not in this component's namespace, so it is not its to read.
func configError() error {
	if base == "" {
		return errors.New("EDGE_API_BASE is required")
	}
	if apiKeyHeader != "" {
		if !validHeaderName(apiKeyHeader) {
			return fmt.Errorf("EDGE_API_KEY_HEADER=%q is not a valid HTTP header name", apiKeyHeader)
		}
		if upstreamIsGateway {
			return errors.New("EDGE_API_KEY_HEADER is for a provider upstream; gateway-specific custom authentication is not supported")
		}
		if apiKey == "" {
			return errors.New("EDGE_API_KEY_HEADER is set but EDGE_API_KEY is empty")
		}
	}
	if maxCost > 0 && priceIn == 0 && priceOut == 0 && costHeader == "" {
		return errors.New("EDGE_MAX_COST_USD is set with nothing to price it by: give EDGE_PRICE_IN/EDGE_PRICE_OUT, or EDGE_COST_HEADER if the upstream reports what it charged")
	}
	if onLimit != "refuse" && onLimit != "kill" {
		return errors.New("EDGE_ON_LIMIT must be refuse or kill")
	}
	// A bound nobody can read is a bound nobody gets: helm renders a bare
	// 1000000 as "1e+06", and the run that asked to be capped went uncapped
	// without a word. Say so at boot rather than at the invoice.
	for _, k := range []string{
		"EDGE_MAX_TOKENS", "EDGE_MAX_COST_USD", "EDGE_MAX_REQUEST_BYTES",
		"EDGE_MAX_RECORD_BYTES", "EDGE_MAX_RETRIES",
		"EDGE_PRICE_IN", "EDGE_PRICE_CACHE_READ", "EDGE_PRICE_CACHE_WRITE", "EDGE_PRICE_OUT",
	} {
		if v := os.Getenv(k); v != "" {
			if _, err := strconv.ParseFloat(v, 64); err != nil {
				return fmt.Errorf("%s=%q is not a number", k, v)
			}
		}
	}
	return nil
}

func main() {
	// Rule 16: readiness is reported by the binary itself, so no shell is needed
	// and the image can be scratch.
	if len(os.Args) > 1 && os.Args[1] == "health" {
		os.Exit(probeHealth(listen))
	}
	if len(os.Args) == 3 && os.Args[1] == "cat" {
		if err := catRecord(os.Args[2], os.Stdout); err != nil {
			log.Fatal(err)
		}
		return
	}

	http.HandleFunc("/health", func(w http.ResponseWriter, _ *http.Request) {
		_, _ = w.Write([]byte("ok"))
	})

	if err := configError(); err != nil {
		log.Fatal(err)
	}
	// Made at bring-up, so the launcher can tell an edge that keeps the time
	// from one that does not (benchmarks rule 14d), but dated at the epoch: only
	// a forwarded call moves the mark (edge rule 23).
	if activity != "" {
		err := os.MkdirAll(filepath.Dir(activity), 0o755)
		if err == nil {
			err = os.WriteFile(activity, nil, 0o644)
		}
		if err == nil {
			err = os.Chtimes(activity, time.Unix(0, 0), time.Unix(0, 0))
		}
		if err != nil {
			log.Println("activity:", err)
		}
	}
	http.HandleFunc("/", handle)
	// Never the upstream: the log sits in /output, which the agent can read.
	log.Printf("edge recording to %s%s", out, capNotice())
	log.Fatal(http.ListenAndServe(listen, nil))
}
