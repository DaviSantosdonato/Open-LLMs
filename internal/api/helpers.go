package api

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"sync"
	"time"

	"github.com/OpenWorld-lab/Open-LLMs/internal/backend"
	"github.com/OpenWorld-lab/Open-LLMs/internal/catalog"
)

// helperIdle: sem uso por este tempo, a ajudante fecha e devolve a memoria.
const helperIdle = 5 * time.Minute

// helpers guarda as IAs ajudantes ligadas, uma de cada tipo.
type helpers struct {
	mu     sync.Mutex
	on     map[string]*helper
	closed bool
}

type helper struct {
	id    string
	h     *backend.Helper
	using int
	timer *time.Timer
}

func (hs *helpers) close() {
	hs.mu.Lock()
	defer hs.mu.Unlock()
	hs.closed = true
	for k, h := range hs.on {
		h.h.Close()
		delete(hs.on, k)
	}
}

type progress func(label string, done, total int64)

func quiet(string, int64, int64) {}

// helper devolve o endereco da ajudante deste tipo, num llama-server,
// baixando e ligando se precisar. Chame done quando terminar de usar.
func (s *Server) helper(ctx context.Context, kind string, m catalog.Model, prog progress, args ...string) (url string, done func(), err error) {
	return s.keep(kind, m.ID, func() (*backend.Helper, error) {
		step := func(label string) func(int64, int64) { return func(d, t int64) { prog(label, d, t) } }
		if err := s.R.InstallEngineCtx(ctx, step("Instalando o llama.cpp")); err != nil {
			return nil, err
		}
		if err := s.R.InstallModelCtx(ctx, m, step("Baixando "+m.Label)); err != nil {
			return nil, err
		}
		if m.Sees() {
			if err := s.R.InstallVisionCtx(ctx, m, step("Baixando "+m.Label)); err != nil {
				return nil, err
			}
			args = append(args, "--mmproj", s.R.VisionPath(m), "--no-mmproj-offload")
		}
		prog("Ligando "+m.Label, 0, 0)
		return backend.StartHelper(s.R, kind, append([]string{"-m", s.R.ModelPath(m), "-ngl", "0"}, args...)...)
	})
}

// keep reaproveita a ajudante deste tipo que ja esta ligada, ou liga com start.
func (s *Server) keep(kind, id string, start func() (*backend.Helper, error)) (url string, done func(), err error) {
	hs := &s.help
	hs.mu.Lock()
	defer hs.mu.Unlock()
	if hs.closed {
		return "", nil, errors.New("o motor esta fechando")
	}
	h := hs.on[kind]
	if h != nil && (h.id != id || !h.h.Alive()) && h.using == 0 {
		h.timer.Stop()
		h.h.Close()
		delete(hs.on, kind)
		h = nil
	}
	if h == nil {
		b, err := start()
		if err != nil {
			return "", nil, err
		}
		h = &helper{id: id, h: b}
		h.timer = time.AfterFunc(helperIdle, func() { hs.idle(kind, h) })
		if hs.on == nil {
			hs.on = map[string]*helper{}
		}
		hs.on[kind] = h
	}
	h.using++
	h.timer.Stop()
	return h.h.URL(), func() {
		hs.mu.Lock()
		defer hs.mu.Unlock()
		if h.using--; h.using == 0 {
			h.timer.Reset(helperIdle)
		}
	}, nil
}

func (hs *helpers) idle(kind string, h *helper) {
	hs.mu.Lock()
	defer hs.mu.Unlock()
	if h.using == 0 && hs.on[kind] == h {
		h.h.Close()
		delete(hs.on, kind)
	}
}

// ask manda um pedido em JSON para uma ajudante e le a resposta.
func ask(ctx context.Context, url string, body, answer any) error {
	b, err := json.Marshal(body)
	if err != nil {
		return err
	}
	req, err := http.NewRequestWithContext(ctx, "POST", url, bytes.NewReader(b))
	if err != nil {
		return err
	}
	req.Header.Set("Content-Type", "application/json")
	return send(req, answer)
}

func send(req *http.Request, answer any) error {
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	if resp.StatusCode/100 != 2 {
		b, _ := io.ReadAll(io.LimitReader(resp.Body, 2000))
		var e struct {
			Error struct{ Message string }
		}
		if json.Unmarshal(b, &e) == nil && e.Error.Message != "" {
			b = []byte(e.Error.Message)
		}
		return fmt.Errorf("o programa da IA respondeu %d: %s", resp.StatusCode, b)
	}
	return json.NewDecoder(resp.Body).Decode(answer)
}
