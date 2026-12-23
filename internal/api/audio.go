package api

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"mime/multipart"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/OpenWorld-lab/Open-LLMs/internal/audio"
	"github.com/OpenWorld-lab/Open-LLMs/internal/catalog"
	"github.com/OpenWorld-lab/Open-LLMs/internal/docs"
)

const (
	maxAudio = 200 << 20 // o arquivo inteiro
	partSecs = 30        // partes que a IA ouve de uma vez
)

// HearFunc escreve o que um pedaco curto de gravacao diz.
type HearFunc func(ctx context.Context, pcm []float32, lang string, prog progress) (string, error)

func (s *Server) hear(ctx context.Context, pcm []float32, lang string, prog progress) (string, error) {
	url, done, err := s.helper(ctx, "ouvir", catalog.Listener, prog, "-c", "4096", "-np", "1", "--cache-ram", "0", "--jinja")
	if err != nil {
		return "", err
	}
	defer done()
	var b bytes.Buffer
	m := multipart.NewWriter(&b)
	w, _ := m.CreateFormFile("file", "parte.wav")
	w.Write(audio.WAV(pcm))
	if lang != "" {
		m.WriteField("language", lang)
	}
	m.WriteField("temperature", "0")
	m.Close()
	req, err := http.NewRequestWithContext(ctx, "POST", url+"/v1/audio/transcriptions", &b)
	if err != nil {
		return "", err
	}
	req.Header.Set("Content-Type", m.FormDataContentType())
	var r struct{ Text string }
	if err := send(req, &r); err != nil {
		return "", err
	}
	return strings.TrimSpace(r.Text), nil
}

// write escreve o que a gravacao inteira diz, em partes.
func (s *Server) write(ctx context.Context, pcm []float32, lang string, prog progress) (string, error) {
	var texts []string
	parts := audio.Split(pcm, partSecs)
	for i, part := range parts {
		if audio.Silent(part) {
			continue
		}
		prog("Ouvindo", int64(i), int64(len(parts)))
		t, err := s.Hear(ctx, part, lang, prog)
		if err != nil {
			return "", err
		}
		if t != "" {
			texts = append(texts, t)
		}
	}
	return strings.Join(texts, " "), nil
}

// readFile (POST /v1/ler) le um documento ou uma gravacao deste PC e devolve
// o texto. A resposta vem em linhas de JSON: o andamento e, no fim, o texto.
func (s *Server) readFile(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Caminho string `json:"caminho"`
	}
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 1<<20)).Decode(&req); err != nil {
		fail(w, 400, "pedido invalido: "+err.Error())
		return
	}
	st, err := os.Stat(req.Caminho)
	if !filepath.IsAbs(req.Caminho) || err != nil || !st.Mode().IsRegular() {
		fail(w, 404, "nao achei este arquivo: mande o caminho completo")
		return
	}
	line := func(v any) {
		json.NewEncoder(w).Encode(v)
		if f, ok := w.(http.Flusher); ok {
			f.Flush()
		}
	}
	w.Header().Set("Content-Type", "application/x-ndjson")
	last := time.Time{}
	text, kind, err := s.fileText(r.Context(), req.Caminho, st.Size(), func(label string, done, total int64) {
		if time.Since(last) > 200*time.Millisecond {
			last = time.Now()
			line(map[string]any{"status": label, "feito": done, "total": total})
		}
	})
	if err != nil {
		line(map[string]any{"erro": err.Error()})
		return
	}
	line(map[string]any{"texto": text, "tipo": kind})
}

func (s *Server) fileText(ctx context.Context, p string, size int64, prog progress) (text, kind string, err error) {
	switch strings.ToLower(filepath.Ext(p)) {
	case ".mp3", ".wav", ".flac", ".ogg", ".oga", ".opus", ".m4a":
		if size > maxAudio {
			return "", "", errors.New("o áudio passa de 200 MB")
		}
		raw, err := os.ReadFile(p)
		if err != nil {
			return "", "", err
		}
		pcm, err := audio.Read(raw)
		if err != nil {
			return "", "", err
		}
		text, err := s.write(ctx, pcm, "", prog)
		if err == nil && text == "" {
			err = errors.New("não ouvi ninguém falando neste áudio")
		}
		return text, "audio", err
	}
	pages, err := docs.Read(p)
	if err != nil {
		return "", "", err
	}
	var sb strings.Builder
	for _, pg := range pages {
		if pg.Where != "" {
			sb.WriteString("[" + pg.Where + "]\n")
		}
		sb.WriteString(pg.Text + "\n\n")
	}
	return strings.TrimSpace(sb.String()), "documento", nil
}

// transcribe segue a rota da OpenAI: um formulario com o arquivo em "file".
func (s *Server) transcribe(w http.ResponseWriter, r *http.Request) {
	start := time.Now()
	r.Body = http.MaxBytesReader(w, r.Body, maxAudio+1<<20)
	if err := r.ParseMultipartForm(32 << 20); err != nil {
		var big *http.MaxBytesError
		if errors.As(err, &big) {
			fail(w, 413, "o audio passa de 200 MB")
			return
		}
		fail(w, 400, "mande um formulario com o audio no campo file")
		return
	}
	defer r.MultipartForm.RemoveAll()
	f, _, err := r.FormFile("file")
	if err != nil {
		fail(w, 400, "falta o audio, no campo file")
		return
	}
	defer f.Close()
	if m := strings.TrimPrefix(r.FormValue("model"), "open-llms/"); m != "" && m != catalog.Listener.ID && m != "whisper-1" {
		fail(w, 404, fmt.Sprintf("a IA %q nao transcreve audio; use %s", m, catalog.Listener.ID))
		return
	}
	format := r.FormValue("response_format")
	if format != "" && format != "json" && format != "text" {
		fail(w, 400, "response_format precisa ser json ou text")
		return
	}
	raw, err := io.ReadAll(f)
	if err != nil {
		fail(w, 400, "nao consegui receber o audio")
		return
	}
	pcm, err := audio.Read(raw)
	if err != nil {
		fail(w, 400, err.Error())
		return
	}
	text, err := s.write(r.Context(), pcm, r.FormValue("language"), quiet)
	if err != nil {
		if r.Context().Err() == nil {
			fail(w, 500, err.Error())
		}
		return
	}
	if format == "text" {
		w.Header().Set("Content-Type", "text/plain; charset=utf-8")
		io.WriteString(w, text+"\n")
		return
	}
	writeJSON(w, map[string]any{"text": text, "open_llms": map[string]any{
		"duracao": float64(len(pcm)) / audio.Rate, "segundos": time.Since(start).Seconds()}})
}
