package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

// A 1x1 png: real bytes, so the sha the tests expect is the sha of what decodes.
var png1 = []byte("\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89")

func shaHex(b []byte) string { s := sha256.Sum256(b); return hex.EncodeToString(s[:]) }

func imagesDir(t *testing.T) string {
	t.Helper()
	out = filepath.Join(t.TempDir(), "model", "calls.jsonl")
	return filepath.Join(filepath.Dir(out), "images")
}

func TestPlaceholdersRewriteEveryWire(t *testing.T) {
	dir := imagesDir(t)
	b64 := base64.StdEncoding.EncodeToString(png1)
	want := fmt.Sprintf("edge-image:image/png:%s:%d", shaHex(png1), len(png1))
	body := `{"messages":[
	  {"role":"user","content":[{"type":"text","text":"hi"},
	    {"type":"image_url","image_url":{"url":"data:image/png;base64,` + b64 + `"}}]},
	  {"role":"user","content":[{"type":"image","source":{"type":"base64","media_type":"image/png","data":"` + b64 + `"}},
	    {"type":"tool_result","content":[{"type":"image","source":{"type":"base64","media_type":"image/png","data":"` + b64 + `"}}]}]}],
	 "input":[{"type":"input_image","image_url":"data:image/png;base64,` + b64 + `"}],
	 "contents":[{"parts":[{"inlineData":{"mimeType":"image/png","data":"` + b64 + `"}},
	                       {"inline_data":{"mime_type":"image/png","data":"` + b64 + `"}}]}]}`
	got := string(placeholders([]byte(body)))
	if strings.Contains(got, b64) {
		t.Fatalf("base64 left in the record: %s", got)
	}
	if n := strings.Count(got, want); n != 6 {
		t.Fatalf("want 6 placeholders %q, got %d in %s", want, n, got)
	}
	if !strings.Contains(got, `"text":"hi"`) {
		t.Errorf("text part lost: %s", got)
	}
	file, err := os.ReadFile(filepath.Join(dir, shaHex(png1)+".png"))
	if err != nil || !bytes.Equal(file, png1) {
		t.Fatalf("image file: %v %q", err, file)
	}
}

func TestRecordWithoutImagesIsVerbatim(t *testing.T) {
	imagesDir(t)
	// Key order and spacing a re-marshal would change.
	body := []byte(`{"model": "x",  "messages":[{"role":"user","content":"a <b> & c"}],"a":1}`)
	if got := placeholders(body); !bytes.Equal(got, body) {
		t.Fatalf("a body with no images changed:\n%s\n%s", body, got)
	}
}

// Past the quick reject: a "data" key with no image beside it walks the whole
// body, and must still come back as the agent's bytes, not a re-marshal.
func TestDataKeyWithoutImageIsVerbatim(t *testing.T) {
	imagesDir(t)
	body := []byte(`{"z": 1.0, "data": "x",  "tools":[{"input":{"data":"AAAA","note":"<b>"}}], "a": 1e3}`)
	if got := placeholders(body); !bytes.Equal(got, body) {
		t.Fatalf("a body with a data key but no image changed:\n%s\n%s", body, got)
	}
}

func TestNonJSONBodyIsVerbatim(t *testing.T) {
	imagesDir(t)
	body := []byte("not json data:image/png;base64,AAAA")
	if got := placeholders(body); !bytes.Equal(got, body) {
		t.Fatalf("a non-JSON body changed: %s", got)
	}
}

func TestBadBase64IsLeftAlone(t *testing.T) {
	dir := imagesDir(t)
	body := []byte(`{"messages":[{"role":"user","content":[{"type":"image_url","image_url":{"url":"data:image/png;base64,@@@not-base64@@@"}}]}]}`)
	if got := placeholders(body); !bytes.Equal(got, body) {
		t.Fatalf("undecodable base64 was rewritten: %s", got)
	}
	if _, err := os.Stat(dir); err == nil {
		if ents, _ := os.ReadDir(dir); len(ents) > 0 {
			t.Errorf("a file was written for undecodable base64: %v", ents)
		}
	}
}

func TestUnservableMediaGetsPlaceholderButNoFile(t *testing.T) {
	dir := imagesDir(t)
	svg := []byte("<svg/>")
	b64 := base64.StdEncoding.EncodeToString(svg)
	body := []byte(`{"messages":[{"role":"user","content":[{"type":"image","source":{"type":"base64","media_type":"image/svg+xml","data":"` + b64 + `"}}]}]}`)
	got := string(placeholders(body))
	if !strings.Contains(got, "edge-image:image/svg+xml:"+shaHex(svg)) {
		t.Fatalf("no placeholder: %s", got)
	}
	if ents, _ := os.ReadDir(dir); len(ents) > 0 {
		t.Errorf("an svg was written: %v", ents)
	}
}

func TestSameImageWrittenOnce(t *testing.T) {
	dir := imagesDir(t)
	b64 := base64.StdEncoding.EncodeToString(png1)
	part := `{"type":"image_url","image_url":{"url":"data:image/png;base64,` + b64 + `"}}`
	body := []byte(`{"messages":[{"role":"user","content":[` + part + `,` + part + `]}]}`)
	placeholders(body)
	ents, _ := os.ReadDir(dir)
	if len(ents) != 1 {
		t.Fatalf("want one file, got %v", ents)
	}
	f := filepath.Join(dir, ents[0].Name())
	old := time.Now().Add(-time.Hour)
	if err := os.Chtimes(f, old, old); err != nil {
		t.Fatal(err)
	}
	placeholders(body)
	if st, _ := os.Stat(f); !st.ModTime().Equal(old) {
		t.Errorf("an existing image was rewritten")
	}
}

// The case this exists for: Video-MME-v2's 64 frames (~9.8 MB) went past the 8
// MiB record cap and lost the question. The model still gets the original bytes.
func TestVideoSizedRequestRecordsWhole(t *testing.T) {
	edge, _, bods := edgeAgainst(t, func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("content-type", "application/json")
		_, _ = w.Write([]byte(`{"choices":[{"message":{"content":"F"}}]}`))
	})
	maxRecord = 8 << 20
	var parts []string
	for i := 0; i < 64; i++ {
		frame := bytes.Repeat([]byte{byte(i)}, 115000) // ~153 KB of base64 each
		parts = append(parts, `{"type":"image_url","image_url":{"url":"data:image/jpeg;base64,`+
			base64.StdEncoding.EncodeToString(frame)+`"}}`)
	}
	parts = append(parts, `{"type":"text","text":"These are the frames of a video."}`,
		`{"type":"text","text":"Question: who?\nA. x\nB. y"}`)
	body := `{"model":"eval-model","messages":[{"role":"user","content":[` + strings.Join(parts, ",") + `]}]}`
	resp := post(t, edge.URL+"/openai/v1/chat/completions", body, nil)
	_, _ = io.Copy(io.Discard, resp.Body)
	resp.Body.Close()

	c := records(t)[0]
	if c.Truncated {
		t.Fatalf("recorded as truncated (%d bytes)", len(c.Request))
	}
	if !strings.Contains(c.Request, "Question: who?") || strings.Contains(c.Request, ";base64,") {
		t.Fatalf("the record lost the question or kept base64 (%d bytes)", len(c.Request))
	}
	// Byte for byte what the edge forwarded before images were placeholdered:
	// the agent's body with only its model pinned.
	if got := (*bods)[0]; !bytes.Equal(got, pin([]byte(body), model)) {
		t.Fatalf("the upstream body is not the agent's (%d vs %d bytes)", len(got), len(body))
	}
	if ents, _ := os.ReadDir(filepath.Join(filepath.Dir(out), "images")); len(ents) != 64 {
		t.Errorf("want 64 image files, got %d", len(ents))
	}
}

func TestJpgAndUpperCaseMediaAreKept(t *testing.T) {
	dir := imagesDir(t)
	b64 := base64.StdEncoding.EncodeToString(png1)
	body := []byte(`{"messages":[{"role":"user","content":[{"type":"image_url","image_url":{"url":"data:image/jpg;base64,` + b64 + `"}},
	  {"type":"image","source":{"type":"base64","media_type":"IMAGE/PNG","data":"` + b64 + `"}}]}]}`)
	got := string(placeholders(body))
	for _, want := range []string{"edge-image:image/jpeg:" + shaHex(png1), "edge-image:image/png:" + shaHex(png1)} {
		if !strings.Contains(got, want) {
			t.Errorf("want %s in %s", want, got)
		}
	}
	for _, f := range []string{shaHex(png1) + ".jpg", shaHex(png1) + ".png"} {
		if _, err := os.Stat(filepath.Join(dir, f)); err != nil {
			t.Errorf("no file %s: %v", f, err)
		}
	}
}

// A text document's data is the document, not base64, even when it happens to decode.
func TestTextDocumentDataIsLeftAlone(t *testing.T) {
	imagesDir(t)
	body := []byte(`{"messages":[{"role":"user","content":[{"type":"document","source":{"type":"text","media_type":"text/plain","data":"Test"}}]}]}`)
	if got := placeholders(body); !bytes.Equal(got, body) {
		t.Fatalf("a text document was rewritten: %s", got)
	}
}
