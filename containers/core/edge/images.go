package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"log"
	"os"
	"path/filepath"
	"strings"
	"sync"
)

// Images in the recorded copy of a request become placeholders, and each one is
// written once beside the record, under images/. Only the record changes: the
// upstream always gets the agent's bytes.
//
// Why: base64 images made records unreadable. Video-MME-v2 sends 64 frames
// (~9.8 MB), so the 8 MiB cap cut its question off. An agent run resends every
// earlier screenshot on every turn, so its records grow with the square of its
// turns. A placeholder is a few dozen bytes, and an image an agent resends is
// stored once.
//
//	edge-image:<media type>:<sha256 of the decoded bytes>:<decoded size>
//
// It goes where the base64 was, in the wire's own shape: an openai or
// responses data URL, an anthropic source.data, a gemini inlineData.data.

const placeholderPrefix = "edge-image:"

// What the dashboard can serve: the only types worth a file.
var imageExt = map[string]string{
	"image/png": "png", "image/jpeg": "jpg", "image/gif": "gif",
	"image/webp": "webp", "image/bmp": "bmp",
}

var written sync.Map // paths already on disk, so a resent image costs no stat

// placeholders returns the body to record: `body` itself when it is not JSON or
// carries no inline image, else the body with each image replaced.
func placeholders(body []byte) []byte {
	if !bytes.Contains(body, []byte("base64")) && !bytes.Contains(body, []byte(`"data"`)) {
		return body
	}
	dec := json.NewDecoder(bytes.NewReader(body))
	dec.UseNumber() // a re-marshal must not round a number the agent sent
	var v any
	if dec.Decode(&v) != nil {
		return body
	}
	if !rewrite(v) {
		return body
	}
	var out bytes.Buffer
	enc := json.NewEncoder(&out)
	enc.SetEscapeHTML(false)
	if enc.Encode(v) != nil {
		return body
	}
	return bytes.TrimSuffix(out.Bytes(), []byte("\n"))
}

// rewrite replaces every inline image under v in place, reporting whether any.
func rewrite(v any) bool {
	changed := false
	switch x := v.(type) {
	case []any:
		for _, e := range x {
			changed = rewrite(e) || changed
		}
	case map[string]any:
		for k, e := range x {
			if s, ok := e.(string); ok {
				switch {
				case (k == "url" || k == "image_url") && strings.HasPrefix(s, "data:"):
					if p, ok := fromDataURL(s); ok {
						x[k], changed = p, true
					}
				case k == "data":
					// A source of another type ("text", "url") holds its payload
					// as is: a text document's data is the document itself.
					if typ, ok := x["type"].(string); ok && typ != "base64" {
						continue
					}
					media, _ := x["media_type"].(string)
					if media == "" {
						media, _ = x["mimeType"].(string)
					}
					if media == "" {
						media, _ = x["mime_type"].(string)
					}
					if p, ok := keep(media, s); media != "" && ok {
						x[k], changed = p, true
					}
				}
				continue
			}
			changed = rewrite(e) || changed
		}
	}
	return changed
}

// normMedia lower-cases a media type and maps the common misspelling
// image/jpg, so neither costs the image its file.
func normMedia(media string) string {
	media = strings.ToLower(strings.TrimSpace(media))
	if media == "image/jpg" {
		return "image/jpeg"
	}
	return media
}

func fromDataURL(u string) (string, bool) {
	head, data, ok := strings.Cut(strings.TrimPrefix(u, "data:"), ",")
	media, isB64 := strings.CutSuffix(head, ";base64")
	if !ok || !isB64 || !strings.HasPrefix(strings.ToLower(media), "image/") {
		return "", false
	}
	return keep(media, data)
}

// keep decodes one image, writes it under images/ if it is a servable type and
// not already there, and returns its placeholder.
func keep(media, b64 string) (string, bool) {
	media = normMedia(media)
	raw, err := base64.StdEncoding.DecodeString(b64)
	if err != nil {
		return "", false
	}
	sum := sha256.Sum256(raw)
	sha := hex.EncodeToString(sum[:])
	if ext, ok := imageExt[media]; ok {
		dir := filepath.Join(filepath.Dir(out), "images")
		path := filepath.Join(dir, sha+"."+ext)
		if _, done := written.Load(path); !done {
			// Straight to its name: on s3fs the object uploads when the file
			// closes, and a temp-then-rename would be a copy and a delete.
			_, err := os.Stat(path)
			if err != nil {
				if err = os.MkdirAll(dir, 0o755); err == nil {
					err = os.WriteFile(path, raw, 0o644)
				}
			}
			if err != nil {
				log.Println("images:", err) // the next call that sends it tries again
			} else {
				written.Store(path, true)
			}
		}
	}
	return fmt.Sprintf("%s%s:%s:%d", placeholderPrefix, media, sha, len(raw)), true
}
