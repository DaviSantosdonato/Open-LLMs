package backend

import (
	"strings"
	"testing"
)

// As imagens tambem ocupam a conversa: as mais antigas saem quando ela enche.
func TestTrimContaAsImagens(t *testing.T) {
	pic := func(s string) Msg { return Msg{Role: "user", Content: s, Parts: []Part{{Text: s}, {Image: "data:x"}}} }
	hist := []Msg{pic("1"), {Role: "assistant", Content: "a"}, pic("2"), {Role: "assistant", Content: "b"}, pic("3"), {Role: "assistant", Content: "c"}, pic("4")}
	if got := Trim(hist, 4096); len(got) != 3 || got[0].Content != "3" {
		t.Errorf("com 4 mil tokens ficaram %d: %+v", len(got), got)
	}
	if got := Trim(hist, 32768); len(got) != 7 {
		t.Errorf("com 32 mil tokens ficaram %d", len(got))
	}
}

// As instrucoes (regras do agente e memoria) ficam quando a conversa enche.
func TestTrimGuardaAsInstrucoes(t *testing.T) {
	long := strings.Repeat("a", 2000)
	hist := []Msg{{Role: "system", Content: "regras " + long}}
	for range 6 {
		hist = append(hist, Msg{Role: "user", Content: long}, Msg{Role: "assistant", Content: "ok"})
	}
	hist = append(hist, Msg{Role: "user", Content: "fim"})
	got := Trim(hist, 4096)
	total := 0
	for _, m := range got {
		total += len(m.Content)
	}
	if got[0].Role != "system" || got[1].Role != "user" || got[len(got)-1].Content != "fim" || len(got) < 6 || total > 4096*3/4*3 {
		t.Errorf("ficaram %d mensagens, %d letras, a primeira de %s", len(got), total, got[0].Role)
	}
	// instrucoes maiores que tudo: ainda vai a ultima mensagem
	hist[0].Content = strings.Repeat("a", 90000)
	if got := Trim(hist, 4096); len(got) != 2 || got[1].Content != "fim" {
		t.Errorf("com instrucoes enormes ficaram %d", len(got))
	}
}
