// Package backend da uma interface unica para conversar com um modelo,
// seja pelo servidor do llama.cpp, seja pelo motor proprio.
package backend

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"time"

	"github.com/OpenWorld-lab/Open-LLMs/internal/catalog"
	"github.com/OpenWorld-lab/Open-LLMs/internal/chat"
	"github.com/OpenWorld-lab/Open-LLMs/internal/picture"
	"github.com/OpenWorld-lab/Open-LLMs/internal/runner"
	"github.com/OpenWorld-lab/Open-LLMs/model"
)

type Msg struct {
	Role    string
	Content string // o texto (o das partes tambem, quando ha imagens)
	Parts   []Part // so nas mensagens com imagem: texto e imagens, na ordem
	// ferramentas (so no llama.cpp): o que a IA pediu, e a qual pedido a
	// mensagem do papel tool responde
	ToolCalls json.RawMessage
	ToolID    string
}

// Part e um pedaco de uma mensagem com imagem: um texto ou uma imagem
// (data:image/png;base64,...).
type Part struct{ Text, Image string }

// Images conta as imagens da mensagem.
func (m Msg) Images() int {
	n := 0
	for _, p := range m.Parts {
		if p.Image != "" {
			n++
		}
	}
	return n
}

// Join acrescenta outra mensagem no fim desta.
func (m *Msg) Join(o Msg) {
	if m.Parts != nil || o.Parts != nil {
		m.Parts = append(m.parts(), o.parts()...)
	}
	m.Content += "\n\n" + o.Content
}

func (m Msg) parts() []Part {
	if m.Parts != nil || m.Content == "" {
		return m.Parts
	}
	return []Part{{Text: m.Content}}
}

// MarshalJSON escreve a mensagem no formato da API de chat.
func (m Msg) MarshalJSON() ([]byte, error) {
	var content any = m.Content
	if m.Parts != nil {
		list := []any{}
		for _, p := range m.Parts {
			if p.Image != "" {
				list = append(list, map[string]any{"type": "image_url", "image_url": map[string]string{"url": p.Image}})
			} else {
				list = append(list, map[string]string{"type": "text", "text": p.Text})
			}
		}
		content = list
	}
	return json.Marshal(struct {
		Role      string          `json:"role"`
		Content   any             `json:"content"`
		ToolCalls json.RawMessage `json:"tool_calls,omitempty"`
		ToolID    string          `json:"tool_call_id,omitempty"`
	}{m.Role, content, m.ToolCalls, m.ToolID})
}

type Stats struct {
	TokS   float64
	Tokens int
	Ctx    int  // tokens que a conversa ocupa agora
	Cut    bool // parou no limite de tokens (max_tokens), nao sozinha
}

// Limiter e quem sabe parar a resposta num numero de tokens (0 = sem limite).
type Limiter interface {
	SetMaxTokens(n int)
}

// Delta recebe cada pedaco da resposta; thinking=true para o raciocinio.
type Delta func(text string, thinking bool)

type Backend interface {
	Send(ctx context.Context, hist []Msg, d Delta) (Stats, error)
	Reset()
	Close()
	Engine() string
	URL() string // interface web e API, ou "" se nao houver
	CtxMax() int // tamanho maximo da conversa, em tokens
}

// ---------- llama.cpp ----------

type Llama struct {
	p      Params
	cmd    *exec.Cmd
	port   int
	ctxMax int
	done   chan struct{}
}

func freePort() int {
	if l, err := net.Listen("tcp", "127.0.0.1:8080"); err == nil {
		l.Close()
		return 8080
	}
	l, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		return 8081
	}
	defer l.Close()
	return l.Addr().(*net.TCPAddr).Port
}

// StartLlama sobe o llama-server em segundo plano e espera o modelo carregar.
// Com vision, sobe junto o arquivo de visao (que ja tem que estar baixado).
func StartLlama(r runner.Runner, m catalog.Model, ramGB float64, vision bool) (*Llama, error) {
	port := freePort()
	cmd := r.ServerCommand(m, ramGB, port, vision)
	os.MkdirAll(filepath.Join(r.Home, "logs"), 0o755)
	logPath := filepath.Join(r.Home, "logs", "llama-server.log")
	if f, err := os.Create(logPath); err == nil {
		cmd.Stdout, cmd.Stderr = f, f
	}
	if err := cmd.Start(); err != nil {
		return nil, err
	}
	l := &Llama{cmd: cmd, port: port, ctxMax: r.CtxFor(m, ramGB, vision), done: make(chan struct{})}
	go func() { cmd.Wait(); close(l.done) }()
	deadline := time.Now().Add(15 * time.Minute)
	for time.Now().Before(deadline) {
		select {
		case <-l.done:
			return nil, fmt.Errorf("o llama.cpp nao conseguiu abrir a IA%s (detalhes em %s)", loadError(logPath), logPath)
		case <-time.After(300 * time.Millisecond):
		}
		resp, err := http.Get(l.URL() + "/health")
		if err == nil {
			resp.Body.Close()
			if resp.StatusCode == 200 {
				return l, nil
			}
		}
	}
	l.Close()
	return nil, errors.New("o modelo demorou demais para carregar")
}

// loadError acha no registro do llama.cpp por que a IA nao abriu.
func loadError(logPath string) string {
	b, err := os.ReadFile(logPath)
	if err != nil {
		return ""
	}
	for _, l := range strings.Split(string(b), "\n") {
		if i := strings.Index(l, "unknown model architecture"); i >= 0 {
			return ": este tipo de IA ainda nao e suportado, " + strings.TrimSpace(l[i:])
		}
		if i := strings.Index(l, "error loading model: "); i >= 0 {
			return ": " + strings.TrimSpace(l[i+len("error loading model: "):])
		}
	}
	return ""
}

func (l *Llama) URL() string    { return fmt.Sprintf("http://127.0.0.1:%d", l.port) }
func (l *Llama) Engine() string { return "llama.cpp " + runner.LlamaTag }
func (l *Llama) Reset()         {}
func (l *Llama) CtxMax() int    { return l.ctxMax }

func (l *Llama) Close() {
	if l.cmd.Process != nil {
		l.cmd.Process.Kill()
		select {
		case <-l.done:
		case <-time.After(3 * time.Second):
		}
	}
}

func (l *Llama) Send(ctx context.Context, hist []Msg, d Delta) (Stats, error) {
	hist = Trim(hist, l.ctxMax)
	body, err := json.Marshal(l.p.body(hist))
	if err != nil {
		return Stats{}, err
	}
	req, err := http.NewRequestWithContext(ctx, "POST", l.URL()+"/v1/chat/completions", bytes.NewReader(body))
	if err != nil {
		return Stats{}, err
	}
	req.Header.Set("Content-Type", "application/json")
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		if ctx.Err() != nil {
			return Stats{}, nil
		}
		return Stats{}, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != 200 {
		var e struct {
			Error struct {
				Message string `json:"message"`
			} `json:"error"`
		}
		json.NewDecoder(io.LimitReader(resp.Body, 64<<10)).Decode(&e)
		if e.Error.Message != "" {
			return Stats{}, fmt.Errorf("llama.cpp respondeu %s: %s", resp.Status, e.Error.Message)
		}
		return Stats{}, fmt.Errorf("llama.cpp respondeu %s", resp.Status)
	}
	var st Stats
	g := &answerGuard{d: d}
	d = g.feed
	stopped := false // a IA terminou sozinha (e nao por falta de espaco)
	t0 := time.Time{}
	sc := bufio.NewScanner(resp.Body)
	sc.Buffer(make([]byte, 1<<20), 1<<20)
	for sc.Scan() {
		line := sc.Text()
		if !strings.HasPrefix(line, "data: ") {
			continue
		}
		data := strings.TrimPrefix(line, "data: ")
		if data == "[DONE]" {
			break
		}
		var ch struct {
			Choices []struct {
				Delta struct {
					Content   string          `json:"content"`
					Reasoning string          `json:"reasoning_content"`
					Tools     json.RawMessage `json:"tool_calls"`
				} `json:"delta"`
				Finish string `json:"finish_reason"`
			} `json:"choices"`
			Timings *struct {
				N      int     `json:"predicted_n"`
				TokS   float64 `json:"predicted_per_second"`
				Prompt int     `json:"prompt_n"`
				Cache  int     `json:"cache_n"`
			} `json:"timings"`
		}
		if json.Unmarshal([]byte(data), &ch) != nil {
			continue
		}
		if ch.Timings != nil {
			st.Tokens, st.TokS = ch.Timings.N, ch.Timings.TokS
			st.Ctx = ch.Timings.Cache + ch.Timings.Prompt + ch.Timings.N
		}
		for _, c := range ch.Choices {
			if c.Finish == "stop" {
				stopped = true
			}
			if c.Finish == "length" && l.p.MaxTokens > 0 {
				st.Cut = true
			}
			if len(c.Delta.Tools) > 0 && l.p.OnTool != nil {
				g.answered = true
				l.p.OnTool(c.Delta.Tools)
			}
			if c.Delta.Reasoning == "" && c.Delta.Content == "" {
				continue
			}
			if t0.IsZero() {
				t0 = time.Now()
			}
			if c.Delta.Reasoning != "" {
				d(c.Delta.Reasoning, true)
			}
			if c.Delta.Content != "" {
				if !g.answered { // sobra de quando o limite de raciocinio fecha a tag
					c.Delta.Content = strings.TrimPrefix(c.Delta.Content, "</think>")
				}
				d(c.Delta.Content, false)
			}
		}
	}
	if ctx.Err() != nil {
		return st, nil
	}
	if sc.Err() == nil && stopped {
		g.finish()
	}
	return st, sc.Err()
}

// answerGuard cuida do caso em que a IA responde dentro do raciocinio e
// termina sem fechar o <think> (acontece as vezes com o Nemotron): sem isso a
// conversa ficaria sem resposta. Nesse caso, o que ela escreveu vira a resposta.
type answerGuard struct {
	d        Delta
	answered bool
	thought  strings.Builder
}

func (g *answerGuard) feed(s string, think bool) {
	if think {
		g.thought.WriteString(s)
	} else if strings.TrimSpace(s) != "" {
		g.answered = true
	}
	g.d(s, think)
}

// finish so deve ser chamado quando a IA terminou sozinha.
func (g *answerGuard) finish() {
	if t := strings.TrimSpace(g.thought.String()); !g.answered && t != "" {
		g.d(t, false)
	}
}

// ---------- motor proprio ----------

type Motor struct {
	s    *chat.Session
	seen int // mensagens da conversa que ja estao no cache do motor
	stop []string
}

// OpenMotor abre o modelo no motor proprio, com o maior contexto que cabe
// na RAM (o cache do motor e em F16, como o do llama.cpp: 2 bytes por valor).
func OpenMotor(path string, ramGB float64) (*Motor, error) {
	s, err := chat.Open(path, runner.ContextSize(path, ramGB, 2), 0)
	if err != nil {
		return nil, err
	}
	return &Motor{s: s}, nil
}

func (m *Motor) Engine() string { return "motor Open-LLMs" }
func (m *Motor) URL() string    { return "" }
func (m *Motor) Reset()         { m.s.Reset(); m.seen = 0 }
func (m *Motor) CtxMax() int    { return m.s.Ctx() }
func (m *Motor) Close()         { m.s.Close() }

// SetTrace liga (ou desliga, com nil) a visao do que a IA faz por dentro.
func (m *Motor) SetTrace(f func(chat.Step)) { m.s.Trace = f }

// Tracer e o backend que deixa ver a IA por dentro (so o motor proprio).
type Tracer interface{ SetTrace(func(chat.Step)) }

// Measure passa textos pela IA e devolve o pensamento medio por camada.
// Apaga a conversa que estava no cache.
func (m *Motor) Measure(ctx context.Context, texts []string) ([][]float32, error) {
	m.seen = -1
	return m.s.Measure(ctx, texts)
}

// SetSteer liga (ou desliga, com nil) o ajuste de comportamento.
func (m *Motor) SetSteer(v [][]float32) { m.s.SetSteer(v) }

// Steerer e o backend que aceita o ajuste de comportamento (so o motor proprio).
type Steerer interface {
	Measure(ctx context.Context, texts []string) ([][]float32, error)
	SetSteer([][]float32)
}

// Send manda so a ultima mensagem: o motor guarda o resto da conversa no
// cache. Se o cache nao bate com a conversa (conversa reaberta do historico)
// ou vai lotar, ele refaz o cache com as trocas mais recentes que cabem.
func (m *Motor) Send(ctx context.Context, hist []Msg, d Delta) (Stats, error) {
	if len(hist) == 0 {
		return Stats{}, nil
	}
	prev, last := hist[:len(hist)-1], hist[len(hist)-1].Content
	need := m.seen != len(prev)
	if !need && m.s.Pos()+m.s.Count(last)+1024 > m.s.Ctx() {
		need = true // lotou: refaz so com o fim da conversa
	}
	if need {
		if err := m.replay(ctx, prev, m.s.Ctx()*3/4-m.s.Count(last)); err != nil {
			return Stats{}, err
		}
	}
	gctx, halt := context.WithCancel(ctx)
	defer halt()
	cut := &stopper{d: d, stop: m.stop, hit: halt}
	g := &answerGuard{d: cut.feed}
	sp := &thinkSplit{d: g.feed, think: m.s.ThinkOpen()}
	st, err := m.s.Send(gctx, last, sp.feed)
	sp.flush()
	if err == nil && ctx.Err() == nil {
		g.finish()
	}
	cut.flush()
	m.seen = len(hist) + 1
	if cut.done {
		m.seen = -1 // o cache tem mais texto do que a resposta: refaz na proxima
	}
	return Stats{TokS: st.GenTokS, Tokens: st.Tokens, Ctx: m.s.Pos(), Cut: st.Cut}, err
}

// replay poe no cache as trocas mais recentes de prev que cabem em budget tokens.
func (m *Motor) replay(ctx context.Context, prev []Msg, budget int) error {
	type pair struct{ u, a string }
	var pairs []pair
	for i := 0; i < len(prev); i++ {
		if prev[i].Role != "user" {
			continue
		}
		p := pair{u: prev[i].Content}
		if i+1 < len(prev) && prev[i+1].Role == "assistant" {
			p.a = prev[i+1].Content
			i++
		}
		pairs = append(pairs, p)
	}
	start, used := len(pairs), 0
	for start > 0 {
		c := m.s.Count(pairs[start-1].u) + m.s.Count(pairs[start-1].a)
		if used+c > budget {
			break
		}
		used += c
		start--
	}
	m.s.Reset()
	for _, p := range pairs[start:] {
		if err := m.s.Prefill(ctx, p.u, p.a); err != nil {
			if errors.Is(err, chat.ErrFull) {
				break
			}
			return err
		}
	}
	return nil
}

// ImageTokens e o maximo que uma imagem ja preparada ocupa na conversa (um
// token a cada 32x32 pontos, nas IAs que mais gastam).
const ImageTokens = picture.MaxPixels / (32 * 32)

// Trim tira as mensagens mais antigas ate a conversa caber em uns 3/4 do
// contexto (conta uns 3 caracteres por token, por seguranca, e cada imagem
// pelo maximo de tokens dela), sempre mantendo as instrucoes de sistema do
// comeco e a ultima mensagem.
func Trim(hist []Msg, ctxMax int) []Msg {
	size := func(m Msg) int { return len(m.Content) + len(m.ToolCalls) + m.Images()*ImageTokens*3 }
	budget := ctxMax * 3 / 4 * 3
	if len(hist) > 1 && hist[0].Role == "system" {
		rest := Trim(hist[1:], max(0, ctxMax-size(hist[0])*4/9)) // o que sobra do budget
		return append([]Msg{hist[0]}, rest...)
	}
	total := 0
	for _, h := range hist {
		total += size(h)
	}
	for len(hist) > 1 && total > budget {
		total -= size(hist[0])
		hist = hist[1:]
	}
	for len(hist) > 1 && hist[0].Role != "user" {
		hist = hist[1:] // comeca sempre por uma pergunta
	}
	return hist
}

// thinkSplit separa o raciocinio (<think>...</think>) da resposta no texto
// que sai do motor, como o llama.cpp faz. Serve para qualquer IA que pense
// assim; as que nao pensam passam direto.
type thinkSplit struct {
	d       Delta
	think   bool   // dentro do raciocinio
	started bool   // ja saiu texto da resposta
	buf     string // pedaco que pode ser o comeco de uma tag
}

func (t *thinkSplit) feed(s string) {
	t.buf += s
	for t.buf != "" {
		if t.think {
			if i := strings.Index(t.buf, "</think>"); i >= 0 {
				t.emit(t.buf[:i], true)
				t.buf, t.think = t.buf[i+len("</think>"):], false
				continue
			}
			n := len(t.buf) - partialTag(t.buf, "</think>")
			t.emit(t.buf[:n], true)
			t.buf = t.buf[n:]
			return
		}
		if !t.started {
			t.buf = strings.TrimLeft(t.buf, " \n\r\t")
			if strings.HasPrefix(t.buf, "<think>") {
				t.buf, t.think = t.buf[len("<think>"):], true
				continue
			}
			if t.buf == "" || strings.HasPrefix("<think>", t.buf) {
				return // ainda pode virar <think>
			}
			t.started = true
		}
		t.emit(t.buf, false)
		t.buf = ""
	}
}

func (t *thinkSplit) flush() {
	if t.buf != "" {
		t.emit(t.buf, t.think)
		t.buf = ""
	}
}

func (t *thinkSplit) emit(s string, think bool) {
	if s != "" {
		t.d(s, think)
	}
}

// partialTag diz quantos bytes do fim de s podem ser o comeco de tag.
func partialTag(s, tag string) int {
	for n := len(tag) - 1; n > 0; n-- {
		if n <= len(s) && strings.HasSuffix(s, tag[:n]) {
			return n
		}
	}
	return 0
}

// Decoder, Example e SetLora deixam treinar a IA (so o motor proprio).
func (m *Motor) Decoder() (*model.Decoder, error) { return m.s.Decoder() }
func (m *Motor) Example(user, assistant string, max int) (model.Example, bool) {
	return m.s.Example(user, assistant, max)
}
func (m *Motor) SetLora(l *model.Lora) error { m.seen = -1; return m.s.SetLora(l) }

// Learner e o backend que pode ser treinado.
type Learner interface {
	Decoder() (*model.Decoder, error)
	Example(user, assistant string, max int) (model.Example, bool)
	SetLora(l *model.Lora) error
}

// SetMaxTokens limita a proxima resposta do llama.cpp (0 = sem limite).
func (l *Llama) SetMaxTokens(n int) { l.p = Params{MaxTokens: n} }

// SetMaxTokens limita a proxima resposta do motor (0 = sem limite).
func (m *Motor) SetMaxTokens(n int) { m.SetParams(Params{MaxTokens: n}) }
