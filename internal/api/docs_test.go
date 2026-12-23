package api

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

// embFalso: um vetor com a conta de algumas palavras.
func embFalso(ctx context.Context, texts []string, _ progress) ([][]float32, error) {
	var out [][]float32
	for _, t := range texts {
		v := []float32{0.01}
		for _, w := range []string{"piscina", "multa", "gato"} {
			v = append(v, float32(strings.Count(strings.ToLower(t), w)))
		}
		out = append(out, v)
	}
	return out, nil
}

func call(t *testing.T, srv *httptest.Server, method, path, body string) (int, map[string]any) {
	t.Helper()
	req, _ := http.NewRequest(method, srv.URL+path, strings.NewReader(body))
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	var v map[string]any
	json.NewDecoder(resp.Body).Decode(&v)
	return resp.StatusCode, v
}

func TestDocumentosNaConversa(t *testing.T) {
	tt := newTester(t)
	srv := tt.srv
	tt.s.Embed = embFalso
	seen := func() string { h := tt.got[len(tt.got)-1]; return h[len(h)-1].Content }
	dir := t.TempDir()
	os.WriteFile(filepath.Join(dir, "regras.txt"), []byte("A piscina fecha às segundas."), 0o644)
	os.WriteFile(filepath.Join(dir, "multas.md"), []byte("A multa por barulho é de 350 reais."), 0o644)
	os.WriteFile(filepath.Join(dir, "~$regras.docx"), []byte("lixo"), 0o644)
	os.WriteFile(filepath.Join(dir, "ruim.pdf"), []byte("lixo"), 0o644)
	b, _ := json.Marshal(map[string]string{"caminho": dir})
	if c, v := call(t, srv, "POST", "/v1/documentos", string(b)); c != 202 || v["na_fila"] != 3.0 {
		t.Fatalf("%d %v", c, v)
	}
	var list map[string]any
	for range 1000 { // o leitor de PDF leva uns segundos para ligar
		if _, list = call(t, srv, "GET", "/v1/documentos", ""); list["lendo"] == nil {
			break
		}
		time.Sleep(20 * time.Millisecond)
	}
	if d := list["data"].([]any); len(d) != 2 {
		t.Fatalf("documentos: %v", list)
	}
	if e := list["erros"].([]any); len(e) != 1 || e[0].(map[string]any)["nome"] != "ruim.pdf" {
		t.Errorf("erros: %v", e)
	}
	_, v := call(t, srv, "POST", "/v1/chat/completions", `{"model":"qwen3-0.6b","messages":[{"role":"user","content":"quanto é a multa por fazer barulho de noite aqui no prédio?"}],"open_llms":{"documentos":["*"],"sem_memoria":true}}`)
	src := v["open_llms"].(map[string]any)["fontes"].([]any)
	if src[0].(map[string]any)["nome"] != "multas.md" {
		t.Errorf("fontes: %v", src)
	}
	last := seen()
	if !strings.Contains(last, "350 reais") || !strings.HasSuffix(last, "aqui no prédio?") {
		t.Errorf("a IA recebeu: %s", last)
	}
	// sem pedir, os documentos ficam de fora
	call(t, srv, "POST", "/v1/chat/completions", `{"model":"qwen3-0.6b","messages":[{"role":"user","content":"oi"}],"open_llms":{"sem_memoria":true}}`)
	if strings.Contains(seen(), "trecho") {
		t.Error("vazou documento numa conversa comum")
	}
	id := list["data"].([]any)[0].(map[string]any)["id"].(string)
	if c, _ := call(t, srv, "DELETE", "/v1/documentos/"+id, ""); c != 200 {
		t.Error("nao apagou:", c)
	}
	if c, _ := call(t, srv, "POST", "/v1/documentos", `{"caminho":"solto.txt"}`); c != 400 {
		t.Error("aceitou caminho incompleto:", c)
	}
}

func TestEmbeddings(t *testing.T) {
	tt := newTester(t)
	srv := tt.srv
	tt.s.Embed = embFalso
	c, v := call(t, srv, "POST", "/v1/embeddings", `{"model":"embeddinggemma-300m","input":["gato","multa"]}`)
	if d, _ := v["data"].([]any); c != 200 || len(d) != 2 || d[1].(map[string]any)["embedding"].([]any)[2] != 1.0 {
		t.Errorf("%d %v", c, v)
	}
	if _, v = call(t, srv, "POST", "/v1/embeddings", `{"input":"gato","encoding_format":"base64"}`); v["data"].([]any)[0].(map[string]any)["embedding"] != "CtcjPAAAAAAAAAAAAACAPw==" {
		t.Errorf("base64: %v", v)
	}
	for _, b := range []string{`{"input":""}`, `{"input":[]}`, `{"input":3}`, `{"input":"a","encoding_format":"x"}`} {
		if c, _ := call(t, srv, "POST", "/v1/embeddings", b); c != 400 {
			t.Errorf("%s: %d", b, c)
		}
	}
	if c, _ := call(t, srv, "POST", "/v1/embeddings", `{"model":"qwen3-4b","input":"a"}`); c != 404 {
		t.Error("aceitou uma IA de conversa:", c)
	}
}
