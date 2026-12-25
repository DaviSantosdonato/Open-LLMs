package backend

import (
	"encoding/json"
	"testing"
)

func TestTextoDeParada(t *testing.T) {
	run := func(stop []string, in ...string) (string, bool) {
		out := ""
		s := &stopper{d: func(t string, _ bool) { out += t }, stop: stop, hit: func() {}}
		for _, x := range in {
			s.feed(x, false)
		}
		s.flush()
		return out, s.done
	}
	if out, hit := run([]string{"FIM"}, "um dois F", "I", "M três"); out != "um dois " || !hit {
		t.Fatalf("%q %v", out, hit)
	}
	if out, hit := run([]string{"FIM"}, "acabou em FI"); out != "acabou em FI" || hit {
		t.Fatalf("%q %v", out, hit)
	}
	if out, _ := run([]string{"c", "b"}, "abcd"); out != "a" { // vale a que vem primeiro
		t.Fatalf("%q", out)
	}
}

func TestJuntaPedidosDeFerramenta(t *testing.T) {
	calls := JoinTools([]json.RawMessage{
		json.RawMessage(`[{"index":0,"id":"a","type":"function","function":{"name":"tempo","arguments":"{\"ci"}}]`),
		json.RawMessage(`[{"index":1,"id":"b","type":"function","function":{"name":"hora","arguments":"{}"}}]`),
		json.RawMessage(`[{"index":0,"function":{"arguments":"dade\":1}"}}]`),
	})
	if len(calls) != 2 || calls[0].Function.Args != `{"cidade":1}` || calls[0].ID != "a" || calls[1].Function.Name != "hora" {
		t.Fatalf("%+v", calls)
	}
}

func TestLimiteDeRaciocinio(t *testing.T) {
	n := func(i int) *int { return &i }
	if b := (Params{}).body(nil); b["thinking_budget_tokens"] != DefaultThink {
		t.Fatal("sem pedir nada, o raciocinio tem que ter limite", b)
	}
	if b := (Params{Think: n(0)}).body(nil); b["reasoning_effort"] != "none" {
		t.Fatal(b)
	}
	if b := (Params{Think: n(-1)}).body(nil); b["thinking_budget_tokens"] != nil || b["reasoning_effort"] != nil {
		t.Fatal(b)
	}
}
