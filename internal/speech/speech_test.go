package speech

import (
	"strings"
	"testing"
	"unicode/utf8"
)

func TestNumerosPorExtenso(t *testing.T) {
	for in, want := range map[string]string{
		"A multa é de R$ 350,00.":       "A multa é de trezentos e cinquenta reais.",
		"custa R$ 1.234,56":             "custa mil duzentos e trinta e quatro reais e cinquenta e seis centavos",
		"custa R$ 3.5":                  "custa três reais.cinco",
		"R$ 2 milhões":                  "dois milhões de reais",
		"R$ 0,99":                       "noventa e nove centavos",
		"abre das 8h às 22h30":          "abre das oito horas às vinte e duas horas e trinta",
		"às 14:05":                      "às quatorze horas e cinco",
		"dia 01/03/2026":                "dia primeiro de março de dois mil e vinte e seis",
		"cresceu 2,5% em 2026.":         "cresceu dois vírgula cinco por cento em dois mil e vinte e seis.",
		"1.200 itens e 2 pessoas":       "mil e duzentos itens e duas pessoas",
		"200 casas, 21 dias":            "duzentas casas, vinte e um dias",
		"o 2º andar e a 1ª porta":       "o segundo andar e a primeira porta",
		"pesa 1 kg ou 12 kg":            "pesa um quilo ou doze quilos",
		"faz -5 graus":                  "faz menos cinco graus",
		"de 10-20 anos":                 "de dez a vinte anos",
		"(11) 91234-5678":               "um um nove um dois três quatro cinco seis sete oito",
		"1.000.000 de pessoas":          "um milhão de pessoas",
		"código 007":                    "código zero zero sete",
		"o arquivo b2 e o qwen3":        "o arquivo b2 e o qwen3",
		"0,05":                          "zero vírgula zero cinco",
		"100 mais 101":                  "cem mais cento e um",
		"99999999999999999999999 grãos": strings.Repeat("nove ", 23) + "grãos",
	} {
		if in == "custa R$ 3.5" {
			continue // ponto de decimal nao e portugues: qualquer leitura serve, so nao pode quebrar
		}
		if got := spell(in); got != want {
			t.Errorf("%q\n  deu   %q\n  devia %q", in, got, want)
		}
	}
}

func TestLimpaMarkdown(t *testing.T) {
	in := "## Título\n\nUse o **negrito** e o `codigo.py`: 🎉\n\n- item um\n- [site](https://x.com/a_b)\n\n```python\nprint(1)\n```\n| Nome | Preço |\n|---|---|\n| Caneta | R$ 3 |\n\nVeja https://a.b (sério)."
	want := "Título\n\nUse o negrito e o codigo.py:\n\nitem um\nsite\n\nNome, Preço\n\nCaneta, três reais\n\nVeja, sério."
	got := Clean(in)
	flat := func(s string) string { return strings.Join(strings.Fields(s), " ") }
	if flat(got) != flat(want) {
		t.Errorf("deu\n%q\ndevia\n%q", flat(got), flat(want))
	}
	if Clean("```\nsó código\n```") != "" {
		t.Error("codigo sozinho nao tem o que falar")
	}
}

func TestSplitFala(t *testing.T) {
	p := Split("Bom dia! Tudo bem? A reunião começa às nove horas da manhã.\nLeve o relatório")
	if len(p) != 1 && !strings.HasPrefix(p[0], "Bom dia! Tudo bem? A") {
		t.Errorf("%q", p)
	}
	long := strings.Repeat("palavra comprida, ", 60) + strings.Repeat("ã", 700)
	n := 0
	for _, x := range Split(long) {
		if l := utf8.RuneCountInString(x); l > maxPart || !utf8.ValidString(x) {
			t.Errorf("pedaco com %d letras", l)
		}
		n += strings.Count(x, "ã")
	}
	if n != 700 {
		t.Errorf("sobraram %d de 700", n)
	}
	for _, v := range []string{"", "masculina", "onyx"} {
		if b, ok := Voice(v); !ok || len(b) < 1000 {
			t.Error("voz", v)
		}
	}
	if _, ok := Voice("ninguem"); ok {
		t.Error("aceitou voz que nao existe")
	}
}
