package api

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/OpenWorld-lab/Open-LLMs/internal/catalog"
	"github.com/OpenWorld-lab/Open-LLMs/internal/speech"
)

const (
	speechRate = 24000  // amostras por segundo que a IA de voz devolve
	maxSpeech  = 20_000 // letras por pedido, uns 20 minutos de fala
)

// SayFunc fala um pedaco curto de texto: PCM de 16 bits, mono, 24 kHz.
type SayFunc func(ctx context.Context, text string, voice []byte, prog progress) ([]byte, error)

func (s *Server) say(ctx context.Context, text string, voice []byte, prog progress) ([]byte, error) {
	url, done, err := s.helper(ctx, "falar", catalog.Speaker, prog, "-c", "4096", "-np", "1", "--cache-ram", "0")
	if err != nil {
		return nil, err
	}
	defer done()
	letters := float64(utf8.RuneCountInString(text))
	var best []byte
	// de vez em quando a IA para no meio da frase: a fala sai curta demais
	// para o tamanho do texto, e outra semente resolve
	for seed := 1; seed <= 3; seed++ {
		pcm, err := sayOnce(ctx, url, text, voice, seed)
		if err != nil {
			return nil, err
		}
		if len(pcm) > len(best) {
			best = pcm
		}
		if float64(len(pcm))/2/speechRate > letters/30 {
			return pcm, nil
		}
	}
	return best, nil
}

func sayOnce(ctx context.Context, url, text string, voice []byte, seed int) ([]byte, error) {
	b, err := json.Marshal(map[string]any{
		"input":           "... " + text, // sem isto ela come a primeira palavra
		"speaker_ref_b64": base64.StdEncoding.EncodeToString(voice),
		"seed":            seed,
	})
	if err != nil {
		return nil, err
	}
	req, err := http.NewRequestWithContext(ctx, "POST", url+"/tts", bytes.NewReader(b))
	if err != nil {
		return nil, err
	}
	req.Header.Set("Content-Type", "application/json")
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	raw, err := io.ReadAll(io.LimitReader(resp.Body, 64<<20))
	if err != nil {
		return nil, err
	}
	if resp.StatusCode != 200 {
		return nil, fmt.Errorf("o llama.cpp respondeu %d: %.300s", resp.StatusCode, raw)
	}
	pcm, err := wavData(raw)
	return trim(pcm), err
}

// trim corta o silencio das pontas, que a IA as vezes estica por segundos, e
// deixa so a pausa normal entre duas frases.
func trim(pcm []byte) []byte {
	const quiet, edge, pause = 300, speechRate / 25, speechRate * 3 / 10
	n := len(pcm) / 2
	loud := func(i int) bool {
		v := int16(binary.LittleEndian.Uint16(pcm[2*i:]))
		return v > quiet || v < -quiet
	}
	from, to := 0, n
	for from < n && !loud(from) {
		from++
	}
	for to > from && !loud(to-1) {
		to--
	}
	if from == to {
		return nil
	}
	from, to = max(0, from-edge), min(n, to+edge)
	return append(pcm[2*from:2*to:2*to], make([]byte, 2*pause)...)
}

// wavData tira o som de dentro do WAV e confere o formato.
func wavData(b []byte) ([]byte, error) {
	bad := errors.New("a IA de voz devolveu um som que não entendi")
	if len(b) < 12 || string(b[:4]) != "RIFF" {
		return nil, bad
	}
	ok := false
	for b = b[12:]; len(b) >= 8; {
		size := int(binary.LittleEndian.Uint32(b[4:]))
		body := b[8:]
		if size > len(body) {
			size = len(body)
		}
		switch string(b[:4]) {
		case "fmt ":
			ok = size >= 16 && binary.LittleEndian.Uint16(body[2:]) == 1 &&
				binary.LittleEndian.Uint32(body[4:]) == speechRate && binary.LittleEndian.Uint16(body[14:]) == 16
		case "data":
			if !ok {
				return nil, bad
			}
			return body[:size&^1], nil
		}
		b = body[min(size+size&1, len(body)):]
	}
	return nil, bad
}

func speechWAV(pcm []byte) []byte {
	b := make([]byte, 44, 44+len(pcm))
	copy(b, "RIFF")
	binary.LittleEndian.PutUint32(b[4:], uint32(36+len(pcm)))
	copy(b[8:], "WAVEfmt ")
	binary.LittleEndian.PutUint32(b[16:], 16)
	binary.LittleEndian.PutUint16(b[20:], 1)
	binary.LittleEndian.PutUint16(b[22:], 1)
	binary.LittleEndian.PutUint32(b[24:], speechRate)
	binary.LittleEndian.PutUint32(b[28:], speechRate*2)
	binary.LittleEndian.PutUint16(b[32:], 2)
	binary.LittleEndian.PutUint16(b[34:], 16)
	copy(b[36:], "data")
	binary.LittleEndian.PutUint32(b[40:], uint32(len(pcm)))
	return append(b, pcm...)
}

type speechReq struct {
	Model  string   `json:"model"`
	Input  string   `json:"input"`
	Voice  string   `json:"voice"`
	Format string   `json:"response_format"`
	Speed  *float64 `json:"speed"`
}

// speechParts confere o pedido e separa o texto em frases.
func speechParts(w http.ResponseWriter, r *http.Request) (req speechReq, parts []string, voice []byte, ok bool) {
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 1<<20)).Decode(&req); err != nil {
		fail(w, 400, "pedido invalido: "+err.Error())
		return
	}
	voice, found := speech.Voice(req.Voice)
	if !found {
		fail(w, 400, fmt.Sprintf("nao conheco a voz %q: use feminina ou masculina", req.Voice))
		return
	}
	if n := utf8.RuneCountInString(req.Input); n > maxSpeech {
		fail(w, 400, fmt.Sprintf("o texto tem %d letras; o limite e %d", n, maxSpeech))
		return
	}
	if parts = speech.Split(speech.Clean(req.Input)); len(parts) == 0 {
		fail(w, 400, "nao tem nada para ler em voz alta neste texto")
		return
	}
	return req, parts, voice, true
}

// speech segue a rota da OpenAI: devolve a fala inteira em WAV, ou em PCM
// conforme fica pronta.
func (s *Server) speech(w http.ResponseWriter, r *http.Request) {
	req, parts, voice, ok := speechParts(w, r)
	if !ok {
		return
	}
	if m := strings.TrimPrefix(req.Model, "open-llms/"); m != "" && m != catalog.Speaker.ID && !strings.HasPrefix(m, "tts-1") && m != "gpt-4o-mini-tts" {
		fail(w, 404, fmt.Sprintf("a IA %q nao fala; use %s", m, catalog.Speaker.ID))
		return
	}
	if req.Format != "" && req.Format != "wav" && req.Format != "pcm" {
		fail(w, 400, "response_format precisa ser wav ou pcm")
		return
	}
	if req.Speed != nil && *req.Speed != 1 {
		fail(w, 400, "speed ainda nao funciona aqui: a voz fala sempre na velocidade normal")
		return
	}
	var all []byte
	for i, p := range parts {
		pcm, err := s.Say(r.Context(), p, voice, quiet)
		if err != nil {
			if i == 0 || req.Format != "pcm" {
				fail(w, 500, err.Error())
				return
			}
			panic(http.ErrAbortHandler) // ja mandou uma parte: corta, para nao parecer completo
		}
		if req.Format == "pcm" {
			w.Header().Set("Content-Type", "audio/pcm")
			w.Write(pcm)
			if f, ok := w.(http.Flusher); ok {
				f.Flush()
			}
			continue
		}
		all = append(all, pcm...)
	}
	if req.Format != "pcm" {
		w.Header().Set("Content-Type", "audio/wav")
		w.Write(speechWAV(all))
	}
}

// speakLines (POST /v1/falar) devolve linhas de JSON: o andamento e cada frase
// falada, um WAV em base64, assim que fica pronta.
func (s *Server) speakLines(w http.ResponseWriter, r *http.Request) {
	_, parts, voice, ok := speechParts(w, r)
	if !ok {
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
	for i, p := range parts {
		pcm, err := s.Say(r.Context(), p, voice, func(label string, done, total int64) {
			if time.Since(last) > 200*time.Millisecond {
				last = time.Now()
				line(map[string]any{"status": label, "feito": done, "total": total})
			}
		})
		if err != nil {
			line(map[string]any{"erro": err.Error()})
			return
		}
		line(map[string]any{"wav": speechWAV(pcm), "parte": i + 1, "partes": len(parts)})
	}
	line(map[string]any{"fim": true})
}
