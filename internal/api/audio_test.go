package api

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"math"
	"mime/multipart"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/OpenWorld-lab/Open-LLMs/internal/audio"
)

func noise(secs int) []byte {
	pcm := make([]float32, secs*audio.Rate)
	for i := range pcm {
		pcm[i] = float32(0.3 * math.Sin(float64(i)/5))
	}
	return audio.WAV(pcm)
}

func TestTranscricao(t *testing.T) {
	tt := newTester(t)
	n := 0
	tt.s.Hear = func(_ context.Context, pcm []float32, lang string, _ progress) (string, error) {
		n++
		return fmt.Sprintf("parte %d %s", n, lang), nil
	}
	post := func(file []byte, fields ...string) (int, string) {
		var b bytes.Buffer
		m := multipart.NewWriter(&b)
		if file != nil {
			w, _ := m.CreateFormFile("file", "a.wav")
			w.Write(file)
		}
		for i := 0; i < len(fields); i += 2 {
			m.WriteField(fields[i], fields[i+1])
		}
		m.Close()
		resp, err := http.Post(tt.srv.URL+"/v1/audio/transcriptions", m.FormDataContentType(), &b)
		if err != nil {
			t.Fatal(err)
		}
		defer resp.Body.Close()
		s, _ := io.ReadAll(resp.Body)
		return resp.StatusCode, string(s)
	}
	if c, s := post(noise(40), "language", "pt", "model", "whisper-1", "response_format", "text"); c != 200 || s != "parte 1 pt parte 2 pt\n" {
		t.Errorf("%d %q", c, s)
	}
	if c, s := post(audio.WAV(make([]float32, 3*audio.Rate))); c != 200 || !strings.Contains(s, `"text":""`) {
		t.Errorf("silencio: %d %s", c, s)
	}
	if c, _ := post(nil); c != 400 {
		t.Error("sem arquivo:", c)
	}
	if c, _ := post([]byte("isto nao e audio")); c != 400 {
		t.Error("lixo:", c)
	}
	if c, _ := post(noise(1), "response_format", "srt"); c != 400 {
		t.Error("formato:", c)
	}
	if c, _ := post(noise(1), "model", "qwen3-4b"); c != 404 {
		t.Error("ia de conversa:", c)
	}

	// /v1/ler: documentos e audios deste PC
	dir := t.TempDir()
	read := func(name string, body []byte) map[string]any {
		p := filepath.Join(dir, name)
		os.WriteFile(p, body, 0o644)
		b, _ := json.Marshal(map[string]string{"caminho": p})
		resp, err := http.Post(tt.srv.URL+"/v1/ler", "application/json", bytes.NewReader(b))
		if err != nil {
			t.Fatal(err)
		}
		defer resp.Body.Close()
		var v map[string]any
		for d := json.NewDecoder(resp.Body); ; {
			var l map[string]any
			if d.Decode(&l) != nil {
				return v
			}
			v = l
		}
	}
	if v := read("nota.txt", []byte("olá")); v["texto"] != "olá" || v["tipo"] != "documento" {
		t.Error(v)
	}
	if v := read("fala.wav", noise(2)); v["tipo"] != "audio" || !strings.HasPrefix(v["texto"].(string), "parte") {
		t.Error(v)
	}
	if v := read("x.zip", []byte("PK")); v["erro"] == nil {
		t.Error("aceitou zip:", v)
	}
}
