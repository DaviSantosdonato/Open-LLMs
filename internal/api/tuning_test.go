package api

import (
	"encoding/json"
	"strings"
	"testing"
)

func TestFerramentasVaoParaOLlama(t *testing.T) {
	tt := newTester(t)
	body := `{"model":"qwen3-4b","tools":[{"type":"function","function":{"name":"tempo"}}],"messages":[
		{"role":"user","content":"tempo em Natal?"},
		{"role":"assistant","content":null,"tool_calls":[{"id":"x1","type":"function","function":{"name":"tempo","arguments":"{}"}}]},
		{"role":"tool","tool_call_id":"x1","content":"30 graus"}]}`
	if code, b := tt.post(t, body); code != 200 {
		t.Fatal(code, b)
	}
	if tt.opens[0] != "qwen3-4b/llama" {
		t.Fatal(tt.opens)
	}
	h := tt.got[0]
	if len(h) != 3 || h[2].Role != "tool" || h[2].ToolID != "x1" {
		t.Fatalf("%+v", h)
	}
	j, _ := json.Marshal(h[1])
	if !strings.Contains(string(j), `"tool_calls":[{"id":"x1"`) {
		t.Fatal(string(j))
	}
}

func TestAjustesInvalidos(t *testing.T) {
	tt := newTester(t)
	for _, x := range []string{`"temperature":3`, `"top_p":0`, `"stop":5`, `"reasoning_effort":"muito"`, `"tools":{}`} {
		if code, b := tt.post(t, `{"model":"qwen3-4b",`+x+`,"messages":[{"role":"user","content":"oi"}]}`); code != 400 {
			t.Error(x, code, b)
		}
	}
	if len(tt.opens) != 0 {
		t.Error("abriu a IA para um pedido invalido")
	}
}
