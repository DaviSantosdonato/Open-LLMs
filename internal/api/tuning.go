package api

import (
	"encoding/json"
	"errors"
	"fmt"

	"github.com/OpenWorld-lab/Open-LLMs/internal/backend"
)

// tuning sao os campos do formato da OpenAI que mudam a resposta.
type tuning struct {
	Temp          *float64        `json:"temperature"`
	TopP          *float64        `json:"top_p"`
	Seed          *int64          `json:"seed"`
	Stop          json.RawMessage `json:"stop"` // um texto ou uma lista
	Effort        string          `json:"reasoning_effort"`
	Tools         json.RawMessage `json:"tools"`
	ToolChoice    json.RawMessage `json:"tool_choice"`
	ParallelTools *bool           `json:"parallel_tool_calls"`
	Format        json.RawMessage `json:"response_format"`
}

// present diz se o campo veio com algo dentro.
func present(raw json.RawMessage) bool {
	s := string(raw)
	return s != "" && s != "null" && s != "[]"
}

// params confere os campos e monta os ajustes. think (open_llms.pensar) vale
// mais que o reasoning_effort.
func (t tuning) params(think *int) (backend.Params, error) {
	p := backend.Params{Temp: t.Temp, TopP: t.TopP, Seed: t.Seed, Think: think}
	if t.Temp != nil && (*t.Temp < 0 || *t.Temp > 2) {
		return p, errors.New("temperature vai de 0 a 2")
	}
	if t.TopP != nil && (*t.TopP <= 0 || *t.TopP > 1) {
		return p, errors.New("top_p vai de 0 (sem incluir) a 1")
	}
	if present(t.Stop) {
		var one string
		if json.Unmarshal(t.Stop, &one) == nil {
			p.Stop = []string{one}
		} else if json.Unmarshal(t.Stop, &p.Stop) != nil {
			return p, errors.New("stop precisa ser um texto ou uma lista de textos")
		}
	}
	if think == nil && t.Effort != "" {
		n, ok := map[string]int{"none": 0, "minimal": 128, "low": 256, "medium": backend.DefaultThink, "high": 4096, "xhigh": -1, "max": -1}[t.Effort]
		if !ok {
			return p, fmt.Errorf("reasoning_effort %q nao existe: use none, minimal, low, medium, high ou max", t.Effort)
		}
		p.Think = &n
	}
	if present(t.Tools) {
		var list []json.RawMessage
		if json.Unmarshal(t.Tools, &list) != nil {
			return p, errors.New("tools precisa ser uma lista")
		}
		p.Tools, p.ToolChoice, p.ParallelTools = t.Tools, t.ToolChoice, t.ParallelTools
	}
	if present(t.Format) {
		var f struct {
			Type string `json:"type"`
		}
		if json.Unmarshal(t.Format, &f) != nil {
			return p, errors.New("response_format invalido")
		}
		if f.Type != "text" {
			p.Format = t.Format
		}
	}
	return p, nil
}
