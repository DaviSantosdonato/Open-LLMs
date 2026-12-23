package docs

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func text(t *testing.T, p string) string {
	t.Helper()
	pages, err := Read(p)
	if err != nil {
		t.Fatalf("%s: %v", p, err)
	}
	var all []string
	for _, pg := range pages {
		all = append(all, pg.Where+": "+pg.Text)
	}
	return strings.Join(all, "\n")
}

func TestLeCadaFormato(t *testing.T) {
	for _, f := range []string{"manual.pdf", "manual.docx", "manual.odt", "manual.html"} {
		got := text(t, filepath.Join("testdata", f))
		for _, w := range []string{"Condomínio Jacarandá", "exceto às segundas-feiras", "Otávio Brandt", "R$ 350"} {
			if !strings.Contains(got, w) {
				t.Errorf("%s: falta %q em:\n%s", f, w, got)
			}
		}
		if strings.Contains(got, "color:red") {
			t.Errorf("%s: pegou o estilo da pagina", f)
		}
	}
	if got := text(t, "testdata/manual.pdf"); !strings.HasPrefix(got, "página 1: ") {
		t.Errorf("o PDF perdeu a pagina: %.40q", got)
	}
	if got := text(t, "testdata/precos.xlsx"); !strings.Contains(got, "Caneta | 3.5") {
		t.Errorf("planilha: %q", got)
	}
}

func TestTextoAntigoEErros(t *testing.T) {
	dir := t.TempDir()
	w := func(n string, b string) string {
		p := filepath.Join(dir, n)
		os.WriteFile(p, []byte(b), 0o644)
		return p
	}
	if got := text(t, w("a.txt", "a\xe7\xe3o \x93sim\x94")); got != ": ação “sim”" {
		t.Errorf("windows-1252: %q", got)
	}
	if got := text(t, w("b.txt", "\xff\xfeo\x00i\x00")); got != ": oi" {
		t.Errorf("utf-16: %q", got)
	}
	for n, want := range map[string]string{"x.doc": "formato antigo", "x.zip": "ainda não sei ler", "x.docx": "estragado", "x.pdf": "não consegui abrir", "vazio.txt": "não tem texto"} {
		body := "lixo"
		if n == "vazio.txt" {
			body = " \n"
		}
		if _, err := Read(w(n, body)); err == nil || !strings.Contains(err.Error(), want) {
			t.Errorf("%s: %v", n, err)
		}
	}
}

func TestSplitNaoPerdeNada(t *testing.T) {
	var sb strings.Builder
	for i := range 400 {
		sb.WriteString("Frase número " + strings.Repeat("x", i%17+1) + ". ")
		if i%9 == 0 {
			sb.WriteString("\n\n")
		}
	}
	chunks := Split([]Page{{"página 1", sb.String()}, {"página 2", "fim"}})
	all := ""
	for _, c := range chunks {
		if n := len([]rune(c.Text)); n > chunkLen {
			t.Fatalf("trecho com %d letras", n)
		}
		all += c.Text + " "
	}
	for _, w := range strings.Fields(sb.String()) {
		if !strings.Contains(all, w) {
			t.Fatalf("sumiu %q", w)
		}
	}
	if last := chunks[len(chunks)-1]; last.Where != "página 2" || last.Text != "fim" {
		t.Errorf("ultimo: %+v", last)
	}
	// sem nenhum espaco tambem termina
	if n := len(Split([]Page{{"", strings.Repeat("a", 5000)}})); n < 5 || n > 20 {
		t.Errorf("texto sem espaco: %d trechos", n)
	}
}

func TestGuardaBuscaEApaga(t *testing.T) {
	home := t.TempDir()
	p := filepath.Join(home, "a.txt")
	os.WriteFile(p, []byte("x"), 0o644)
	st, _ := os.Stat(p)
	d := Doc{ID: ID(p), Name: "a.txt", Path: p, Size: st.Size(), Mod: st.ModTime(), Chunks: []Chunk{
		{Text: "a piscina abre cedo", Vec: []float32{1, 0}},
		{Text: "a peça tem o código ZX-81", Vec: []float32{0.95, 0.31}},
		{Text: "assunto distante", Vec: []float32{0, 1}}}}
	if err := Save(home, d); err != nil {
		t.Fatal(err)
	}
	all := Load(home)
	if len(all) != 1 || len(all[0].Chunks) != 3 {
		t.Fatalf("leu %+v", all)
	}
	if c, g := all[0].Stale(); c || g {
		t.Error("o arquivo nao mudou")
	}
	if h := Search(all, "horário", []float32{1, 0}, 5); len(h) != 2 || !strings.Contains(h[0].Text, "piscina") {
		t.Errorf("pelo sentido: %+v", h)
	}
	if h := Search(all, "o que é zx-81?", []float32{1, 0}, 5); !strings.Contains(h[0].Text, "ZX-81") {
		t.Errorf("pelo codigo: %+v", h)
	}
	for _, id := range []string{"", "../a", "abc"} {
		if Delete(home, id) == nil {
			t.Errorf("apagou %q", id)
		}
	}
	if err := Delete(home, d.ID); err != nil || len(Load(home)) != 0 {
		t.Error("nao apagou", err)
	}
}
