package backend

import (
	"encoding/json"
	"sort"
	"strings"
)

// DefaultThink e quanto a IA pode pensar antes de responder, em tokens,
// quando quem pediu nao diz. Sem limite, algumas IAs passam varios minutos
// pensando numa resposta curta, porque tudo roda so na CPU.
const DefaultThink = 1024

// Params sao os ajustes de uma resposta. O valor zero e o padrao da IA.
type Params struct {
	MaxTokens  int  // 0: sem limite
	Think      *int // tokens de raciocinio; nil: o padrao, 0: nao pensa, <0: sem limite
	Temp, TopP *float64
	Seed       *int64
	Stop       []string // textos que encerram a resposta (nao aparecem nela)

	// so no llama.cpp, no formato da API de chat
	Tools, ToolChoice, Format json.RawMessage
	ParallelTools             *bool
	OnTool                    func(json.RawMessage) // pedacos do tool_calls, como chegam
}

// NeedsLlama diz se o pedido usa algo que so o llama.cpp faz.
func (p Params) NeedsLlama() bool { return len(p.Tools) > 0 || len(p.Format) > 0 }

// Tuner e o backend que aceita os ajustes. Valem ate a proxima chamada.
type Tuner interface{ SetParams(Params) }

func (l *Llama) SetParams(p Params) { l.p = p }

// body monta o pedido ao llama-server.
func (p Params) body(hist []Msg) map[string]any {
	b := map[string]any{"messages": hist, "stream": true}
	think := DefaultThink
	if p.Think != nil {
		think = *p.Think
	}
	if think == 0 {
		b["reasoning_effort"] = "none"
	} else if think > 0 {
		b["thinking_budget_tokens"] = think
	}
	if p.MaxTokens > 0 {
		b["max_tokens"] = p.MaxTokens
	}
	if p.Temp != nil {
		b["temperature"] = *p.Temp
	}
	if p.TopP != nil {
		b["top_p"] = *p.TopP
	}
	if p.Seed != nil {
		b["seed"] = *p.Seed
	}
	if len(p.Stop) > 0 {
		b["stop"] = p.Stop
	}
	if p.ParallelTools != nil {
		b["parallel_tool_calls"] = *p.ParallelTools
	}
	for k, v := range map[string]json.RawMessage{"tools": p.Tools, "tool_choice": p.ToolChoice, "response_format": p.Format} {
		if len(v) > 0 {
			b[k] = v
		}
	}
	return b
}

// SetParams vale para a conversa no motor proprio. O raciocinio dele ja vem
// desligado; o limite serve para as IAs que sempre pensam (DeepSeek-R1).
func (m *Motor) SetParams(p Params) {
	m.s.MaxTokens = p.MaxTokens
	m.s.MaxThink = DefaultThink
	if p.Think != nil {
		m.s.MaxThink = *p.Think
	}
	m.stop = p.Stop
	m.s.Tune(p.Temp, p.TopP, p.Seed)
}

// stopper corta a resposta no primeiro texto de parada. Segura o fim do texto
// enquanto ele ainda pode ser o comeco de uma parada.
type stopper struct {
	d    Delta
	stop []string
	hit  func()
	buf  string
	done bool
}

func (s *stopper) feed(t string, think bool) {
	if s.done {
		return
	}
	if think || len(s.stop) == 0 {
		s.d(t, think)
		return
	}
	s.buf += t
	first := -1
	for _, x := range s.stop {
		if i := strings.Index(s.buf, x); x != "" && i >= 0 && (first < 0 || i < first) {
			first = i
		}
	}
	if first >= 0 {
		s.buf = s.buf[:first]
		s.flush()
		s.done = true
		s.hit()
		return
	}
	hold := 0
	for _, x := range s.stop {
		hold = max(hold, partialTag(s.buf, x))
	}
	if n := len(s.buf) - hold; n > 0 {
		s.d(s.buf[:n], false)
		s.buf = s.buf[n:]
	}
}

func (s *stopper) flush() {
	if s.buf != "" && !s.done {
		s.d(s.buf, false)
		s.buf = ""
	}
}

// ToolCall e um pedido de ferramenta feito pela IA.
type ToolCall struct {
	Index    int    `json:"-"`
	ID       string `json:"id"`
	Type     string `json:"type"`
	Function struct {
		Name string `json:"name"`
		Args string `json:"arguments"`
	} `json:"function"`
}

// JoinTools junta os pedacos que chegaram no streaming em pedidos inteiros.
func JoinTools(deltas []json.RawMessage) []ToolCall {
	byIdx := map[int]*ToolCall{}
	for _, raw := range deltas {
		var list []struct {
			Index int `json:"index"`
			ToolCall
		}
		if json.Unmarshal(raw, &list) != nil {
			continue
		}
		for _, d := range list {
			c := byIdx[d.Index]
			if c == nil {
				c = &ToolCall{Index: d.Index, Type: "function"}
				byIdx[d.Index] = c
			}
			c.ID += d.ID
			c.Function.Name += d.Function.Name
			c.Function.Args += d.Function.Args
		}
	}
	out := make([]ToolCall, 0, len(byIdx))
	for _, c := range byIdx {
		out = append(out, *c)
	}
	sort.Slice(out, func(a, b int) bool { return out[a].Index < out[b].Index })
	return out
}
