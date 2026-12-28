// The egress gateway: an offline run's one way out, to its model alone (#861).
//
// An HTTPS CONNECT proxy. It opens a tunnel only for a CONNECT that carries a
// run's token as its proxy credential and names a host that token allows;
// everything else is refused, with the reason, and nothing is forwarded. All
// containers of a pod share one address, so the token, which only the edge's
// container holds, is what tells the edge from the agent beside it.
//
// The tokens and their hosts are its configuration and nothing else: never
// inferred from a request. EGRESS_TOKENS is read again on every CONNECT, so a
// launcher adds or ends a run by writing it (a mounted Secret is updated in
// place) and the gateway never restarts.
//
// Stdlib only, one static binary, like the edge: the image is scratch, and
// `start health` is its own readiness probe.
package main

import (
	"crypto/subtle"
	"errors"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"time"
)

var (
	listen = envOr("EGRESS_LISTEN", ":3128")
	// A file of `<token> <host>[:<port>]` lines, or a directory of such files —
	// a Secret mounted whole, one key per run.
	tokens = os.Getenv("EGRESS_TOKENS")
	dialer = net.Dialer{Timeout: 10 * time.Second}
)

func envOr(k, d string) string {
	if v := os.Getenv(k); v != "" {
		return v
	}
	return d
}

// One host a token allows, and where that was said, for the log.
type grant struct{ token, host, source string }

// grants reads the configuration as it is now. A host without a port is :443,
// the port of the HTTPS this gateway carries.
func grants(path string) ([]grant, error) {
	files := []string{path}
	info, err := os.Stat(path)
	if err != nil {
		return nil, err
	}
	if info.IsDir() {
		entries, err := os.ReadDir(path)
		if err != nil {
			return nil, err
		}
		files = files[:0]
		for _, e := range entries {
			// A mounted Secret keeps its data in `..data` and `..<timestamp>`.
			if !strings.HasPrefix(e.Name(), ".") {
				files = append(files, filepath.Join(path, e.Name()))
			}
		}
	}
	var gs []grant
	for _, f := range files {
		b, err := os.ReadFile(f)
		if err != nil {
			if info.IsDir() {
				continue // a subdirectory, or a key removed since the listing
			}
			return nil, err
		}
		for n, line := range strings.Split(string(b), "\n") {
			line = strings.TrimSpace(line)
			if line == "" || strings.HasPrefix(line, "#") {
				continue
			}
			fields := strings.Fields(line)
			if len(fields) != 2 {
				log.Printf("%s:%d: want `<token> <host>`, skipped", f, n+1)
				continue
			}
			host := strings.ToLower(fields[1])
			if _, _, err := net.SplitHostPort(host); err != nil {
				host = net.JoinHostPort(host, "443")
			}
			gs = append(gs, grant{fields[0], host, filepath.Base(f)})
		}
	}
	return gs, nil
}

// runToken is the password of the request's Basic proxy credential, which is
// what HTTPS_PROXY=http://run:<token>@host:port sends.
func runToken(r *http.Request) string {
	auth := r.Header.Get("Proxy-Authorization")
	if auth == "" {
		return ""
	}
	_, pass, _ := (&http.Request{Header: http.Header{"Authorization": {auth}}}).BasicAuth()
	return pass
}

// refuse answers a request the gateway will not carry, and says why: to the
// caller, and in the log.
func refuse(w http.ResponseWriter, r *http.Request, status int, reason string) {
	log.Printf("refused %s %s from %s: %s", r.Method, r.Host, r.RemoteAddr, reason)
	if status == http.StatusProxyAuthRequired {
		w.Header().Set("Proxy-Authenticate", `Basic realm="egress"`)
	}
	http.Error(w, "egress: "+reason, status)
}

func handle(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodConnect {
		if r.URL.Path == "/health" && r.URL.Host == "" {
			_, _ = w.Write([]byte("ok"))
			return
		}
		refuse(w, r, http.StatusMethodNotAllowed, "only CONNECT is carried, for HTTPS to a run's model")
		return
	}
	gs, err := grants(tokens)
	if err != nil {
		refuse(w, r, http.StatusServiceUnavailable, "its tokens cannot be read")
		log.Println("tokens:", err)
		return
	}
	token := runToken(r)
	target := strings.ToLower(r.Host)
	var known bool
	var source string
	for _, g := range gs {
		// Every grant is compared, so the time taken does not say which matched.
		if subtle.ConstantTimeCompare([]byte(token), []byte(g.token)) == 1 && token != "" {
			known = true
			if g.host == target {
				source = g.source
			}
		}
	}
	switch {
	case !known:
		refuse(w, r, http.StatusProxyAuthRequired, "no valid run token")
		return
	case source == "":
		refuse(w, r, http.StatusForbidden, "this run's token does not allow "+r.Host)
		return
	}
	tunnel(w, r, target, source)
}

// tunnel joins the caller to the host for as long as either side keeps it
// open: no deadline, since one model call may stream for minutes.
func tunnel(w http.ResponseWriter, r *http.Request, target, source string) {
	up, err := dialer.DialContext(r.Context(), "tcp", target)
	if err != nil {
		refuse(w, r, http.StatusBadGateway, target+" unreachable")
		return
	}
	defer up.Close()
	hj, ok := w.(http.Hijacker)
	if !ok {
		refuse(w, r, http.StatusInternalServerError, "cannot take over the connection")
		return
	}
	down, buf, err := hj.Hijack()
	if err != nil {
		log.Println("hijack:", err)
		return
	}
	defer down.Close()
	if _, err := down.Write([]byte("HTTP/1.1 200 Connection established\r\n\r\n")); err != nil {
		return
	}
	log.Printf("tunnel %s for %s (%s)", target, r.RemoteAddr, source)
	// TLS has no use for a half-closed stream, so the first side to end the
	// tunnel ends it for both; the deferred closes unblock the other copy.
	done := make(chan struct{}, 2)
	go func() { _, _ = io.Copy(up, buf.Reader); done <- struct{}{} }() // buffered: what followed the CONNECT
	go func() { _, _ = io.Copy(down, up); done <- struct{}{} }()
	<-done
}

// probeHealth is the readiness probe's exit code: 0 when the gateway answers
// on its own port, 1 otherwise.
func probeHealth(addr string) int {
	resp, err := (&http.Client{Timeout: 2 * time.Second}).Get("http://127.0.0.1:" + strings.TrimPrefix(addr, ":") + "/health")
	if err != nil {
		return 1
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return 1
	}
	return 0
}

func configError() error {
	if tokens == "" {
		return errors.New("EGRESS_TOKENS is required: the file, or directory, of `<token> <host>` lines")
	}
	if _, err := grants(tokens); err != nil {
		return fmt.Errorf("EGRESS_TOKENS: %w", err)
	}
	return nil
}

func main() {
	if len(os.Args) > 1 && os.Args[1] == "health" {
		os.Exit(probeHealth(listen))
	}
	if err := configError(); err != nil {
		log.Fatal(err)
	}
	srv := &http.Server{Addr: listen, Handler: http.HandlerFunc(handle), ReadHeaderTimeout: 10 * time.Second}
	log.Printf("egress on %s, tokens from %s", listen, tokens)
	log.Fatal(srv.ListenAndServe())
}
