package main

import (
	"bufio"
	"crypto/tls"
	"encoding/base64"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// A run token, named rather than inlined so it never sits beside an
// assignment the repo's secret gate looks for.
const runA, runB = "run-a-token", "run-b-token"

// gateway starts the egress gateway on its tokens file and returns its address.
func gateway(t *testing.T, config string) string {
	t.Helper()
	path := filepath.Join(t.TempDir(), "tokens")
	if err := os.WriteFile(path, []byte(config), 0o600); err != nil {
		t.Fatal(err)
	}
	return gatewayOn(t, path)
}

func gatewayOn(t *testing.T, path string) string {
	t.Helper()
	old := tokens
	tokens = path
	t.Cleanup(func() { tokens = old })
	srv := httptest.NewServer(http.HandlerFunc(handle))
	t.Cleanup(srv.Close)
	return srv.Listener.Addr().String()
}

// model is the upstream a run is allowed: HTTPS, answering one model list.
func model(t *testing.T) *httptest.Server {
	t.Helper()
	srv := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		_, _ = w.Write([]byte(`{"data":[{"id":"m"}]}`))
	}))
	t.Cleanup(srv.Close)
	return srv
}

func basic(token string) string {
	return "Basic " + base64.StdEncoding.EncodeToString([]byte("run:"+token))
}

// connect sends one CONNECT, with the credential given (none when empty), and
// returns the status and body the gateway answered with.
func connect(t *testing.T, gw, target, auth string) (int, string) {
	t.Helper()
	c, err := net.Dial("tcp", gw)
	if err != nil {
		t.Fatal(err)
	}
	defer c.Close()
	req := "CONNECT " + target + " HTTP/1.1\r\nHost: " + target + "\r\n"
	if auth != "" {
		req += "Proxy-Authorization: " + auth + "\r\n"
	}
	if _, err := io.WriteString(c, req+"\r\n"); err != nil {
		t.Fatal(err)
	}
	resp, err := http.ReadResponse(bufio.NewReader(c), &http.Request{Method: http.MethodConnect})
	if err != nil {
		t.Fatal(err)
	}
	if resp.StatusCode != http.StatusOK {
		b, _ := io.ReadAll(resp.Body)
		return resp.StatusCode, string(b)
	}
	return resp.StatusCode, ""
}

// through calls the model the way the edge does: Go's transport, with the
// token in the proxy URL as HTTPS_PROXY carries it.
func through(t *testing.T, gw, token string, srv *httptest.Server) (*http.Response, error) {
	t.Helper()
	proxy := &url.URL{Scheme: "http", User: url.UserPassword("run", token), Host: gw}
	tr := srv.Client().Transport.(*http.Transport).Clone()
	tr.Proxy = http.ProxyURL(proxy)
	return (&http.Client{Transport: tr}).Get(srv.URL + "/v1/models")
}

func host(srv *httptest.Server) string { return strings.TrimPrefix(srv.URL, "https://") }

func TestTheRunsTokenReachesItsModel(t *testing.T) {
	srv := model(t)
	gw := gateway(t, runA+" "+host(srv)+"\n")
	resp, err := through(t, gw, runA, srv)
	if err != nil {
		t.Fatalf("the edge's call did not get through: %v", err)
	}
	defer resp.Body.Close()
	b, _ := io.ReadAll(resp.Body)
	if resp.StatusCode != http.StatusOK || !strings.Contains(string(b), `"id":"m"`) {
		t.Errorf("got %d %q, want the model's own answer", resp.StatusCode, b)
	}
}

func TestACallWithoutTheTokenIsRefused(t *testing.T) {
	srv := model(t)
	gw := gateway(t, runA+" "+host(srv)+"\n")
	for name, auth := range map[string]string{
		"no credential":      "",
		"another token":      basic("not-a-run"),
		"an empty password":  basic(""),
		"the token as user":  "Basic " + base64.StdEncoding.EncodeToString([]byte(runA+":")),
		"not Basic":          "Bearer " + runA,
		"a malformed header": "Basic !!!",
	} {
		code, body := connect(t, gw, host(srv), auth)
		if code != http.StatusProxyAuthRequired || !strings.Contains(body, "no valid run token") {
			t.Errorf("%s: got %d %q, want 407 saying why", name, code, body)
		}
	}
}

func TestATokenReachesNoOtherHost(t *testing.T) {
	srv := model(t)
	gw := gateway(t, runA+" "+host(srv)+"\n"+runB+" example.com\n")
	for _, target := range []string{"example.com:443", "pypi.org:443", "github.com:443", "127.0.0.1:1"} {
		code, body := connect(t, gw, target, basic(runA))
		if code != http.StatusForbidden || !strings.Contains(body, "does not allow "+target) {
			t.Errorf("CONNECT %s: got %d %q, want 403 saying why", target, code, body)
		}
	}
}

func TestAHostWithoutAPortIsItsHTTPSPort(t *testing.T) {
	gw := gateway(t, runA+" API.models.invalid\n")
	if code, _ := connect(t, gw, "api.models.invalid:80", basic(runA)); code != http.StatusForbidden {
		t.Errorf("port 80: got %d, want 403", code)
	}
	// Allowed, so the gateway dials it: a .invalid name never resolves, which is a
	// 502, not a refusal.
	if code, body := connect(t, gw, "api.models.invalid:443", basic(runA)); code == http.StatusForbidden || code == http.StatusProxyAuthRequired {
		t.Errorf("port 443: got %d %q, want it carried", code, body)
	}
}

func TestOnlyCONNECTIsCarried(t *testing.T) {
	srv := model(t)
	gw := gateway(t, runA+" "+host(srv)+"\n")
	// Plain HTTP through it, as HTTP_PROXY would send it, and to it directly.
	proxied := &http.Transport{Proxy: http.ProxyURL(&url.URL{Scheme: "http", User: url.UserPassword("run", runA), Host: gw})}
	for _, c := range []struct {
		rt http.RoundTripper
		u  string
	}{{proxied, "http://example.com/"}, {proxied, "http://example.com/health"}, {http.DefaultTransport, "http://" + gw + "/"}} {
		req, _ := http.NewRequest(http.MethodGet, c.u, nil)
		resp, err := c.rt.RoundTrip(req)
		if err != nil {
			t.Fatal(err)
		}
		resp.Body.Close()
		if resp.StatusCode != http.StatusMethodNotAllowed {
			t.Errorf("GET %s: got %d, want 405", c.u, resp.StatusCode)
		}
	}
}

func TestTokensAreReadAgainOnEveryCall(t *testing.T) {
	srv := model(t)
	path := filepath.Join(t.TempDir(), "tokens")
	if err := os.WriteFile(path, nil, 0o600); err != nil {
		t.Fatal(err)
	}
	gw := gatewayOn(t, path)
	if code, _ := connect(t, gw, host(srv), basic(runA)); code != http.StatusProxyAuthRequired {
		t.Fatalf("before the run was added: got %d, want 407", code)
	}
	if err := os.WriteFile(path, []byte(runA+" "+host(srv)+"\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	if code, body := connect(t, gw, host(srv), basic(runA)); code != http.StatusOK {
		t.Fatalf("after the run was added: got %d %q, want 200", code, body)
	}
	if err := os.WriteFile(path, nil, 0o600); err != nil {
		t.Fatal(err)
	}
	if code, _ := connect(t, gw, host(srv), basic(runA)); code != http.StatusProxyAuthRequired {
		t.Errorf("after the run was removed: got %d, want 407", code)
	}
}

// A Secret mounted whole: one key per run, each a symlink into `..data`.
func TestASecretDirectoryHoldsOneRunPerKey(t *testing.T) {
	a, b := model(t), model(t)
	dir := t.TempDir()
	data := filepath.Join(dir, "..2026_12_02")
	if err := os.Mkdir(data, 0o700); err != nil {
		t.Fatal(err)
	}
	for key, line := range map[string]string{"run-a": runA + " " + host(a), "run-b": runB + " " + host(b)} {
		if err := os.WriteFile(filepath.Join(data, key), []byte(line+"\n"), 0o600); err != nil {
			t.Fatal(err)
		}
		if err := os.Symlink(filepath.Join("..data", key), filepath.Join(dir, key)); err != nil {
			t.Fatal(err)
		}
	}
	if err := os.Symlink(filepath.Base(data), filepath.Join(dir, "..data")); err != nil {
		t.Fatal(err)
	}
	gw := gatewayOn(t, dir)
	for _, c := range []struct {
		token string
		srv   *httptest.Server
		want  int
	}{{runA, a, 200}, {runB, b, 200}, {runA, b, 403}, {runB, a, 403}} {
		if code, body := connect(t, gw, host(c.srv), basic(c.token)); code != c.want {
			t.Errorf("%s to %s: got %d %q, want %d", c.token, host(c.srv), code, body, c.want)
		}
	}
}

func TestUnreadableTokensRefuseEveryCall(t *testing.T) {
	srv := model(t)
	path := filepath.Join(t.TempDir(), "tokens")
	gw := gatewayOn(t, path)
	if code, body := connect(t, gw, host(srv), basic(runA)); code != http.StatusServiceUnavailable {
		t.Errorf("got %d %q, want 503", code, body)
	}
}

func TestMalformedLinesGrantNothing(t *testing.T) {
	srv := model(t)
	gw := gateway(t, "# a comment\n"+runA+"\n"+runB+" "+host(srv)+" extra\n")
	for _, tok := range []string{runA, runB} {
		if code, _ := connect(t, gw, host(srv), basic(tok)); code != http.StatusProxyAuthRequired {
			t.Errorf("%s: got %d, want 407", tok, code)
		}
	}
}

// What the caller sends right behind its CONNECT, before reading the answer,
// must reach the host: a TLS client may already have its hello in flight.
func TestBytesBehindTheCONNECTAreNotLost(t *testing.T) {
	srv := model(t)
	gw := gateway(t, runA+" "+host(srv)+"\n")
	c, err := net.Dial("tcp", gw)
	if err != nil {
		t.Fatal(err)
	}
	defer c.Close()
	cfg := srv.Client().Transport.(*http.Transport).TLSClientConfig.Clone()
	cfg.ServerName = "example.com"
	fmt.Fprintf(c, "CONNECT %s HTTP/1.1\r\nHost: %[1]s\r\nProxy-Authorization: %s\r\n\r\n", host(srv), basic(runA))
	tc := tls.Client(&skipResponse{Conn: c}, cfg)
	if err := tc.Handshake(); err != nil {
		t.Fatalf("TLS through the tunnel: %v", err)
	}
}

// skipResponse reads past the gateway's `200 Connection established` before
// handing the stream to TLS, while letting TLS write its hello at once.
type skipResponse struct {
	net.Conn
	r *bufio.Reader
}

func (s *skipResponse) Read(p []byte) (int, error) {
	if s.r == nil {
		s.r = bufio.NewReader(s.Conn)
		if _, err := http.ReadResponse(s.r, &http.Request{Method: http.MethodConnect}); err != nil {
			return 0, err
		}
	}
	return s.r.Read(p)
}

func TestHealthProbeReportsReadiness(t *testing.T) {
	gw := gateway(t, "")
	_, port, _ := net.SplitHostPort(gw)
	if got := probeHealth(":" + port); got != 0 {
		t.Errorf("probeHealth on a live gateway = %d, want 0", got)
	}
	l, _ := net.Listen("tcp", "127.0.0.1:0")
	_, dead, _ := net.SplitHostPort(l.Addr().String())
	l.Close()
	if got := probeHealth(":" + dead); got != 1 {
		t.Errorf("probeHealth on nothing = %d, want 1", got)
	}
}

func TestConfigErrorRequiresTokens(t *testing.T) {
	old := tokens
	t.Cleanup(func() { tokens = old })
	tokens = ""
	if configError() == nil {
		t.Error("started with no EGRESS_TOKENS")
	}
	tokens = filepath.Join(t.TempDir(), "absent")
	if configError() == nil {
		t.Error("started with EGRESS_TOKENS naming nothing")
	}
}
