package api

import (
	"io"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/OpenWorld-lab/Open-LLMs/gguf"
	"github.com/OpenWorld-lab/Open-LLMs/internal/catalog"
)

// Uma IA convertida com o servidor ja aberto conversa e aparece na lista, sem
// fechar o app.
func TestConvertidaComOServidorAberto(t *testing.T) {
	old := catalog.Models
	t.Cleanup(func() { catalog.Models = old })
	tt := newTester(t)
	dir := filepath.Join(tt.s.R.ModelDir(), catalog.LocalDir)
	if err := os.MkdirAll(dir, 0o755); err != nil {
		t.Fatal(err)
	}
	list := func() string {
		resp, err := http.Get(tt.srv.URL + "/v1/models")
		if err != nil {
			t.Fatal(err)
		}
		defer resp.Body.Close()
		b, _ := io.ReadAll(resp.Body)
		return string(b)
	}
	convert := func(id string) {
		kvs := []gguf.KV{{Key: "general.architecture", Val: "gpt-oss"}, {Key: "general.name", Val: id}}
		if err := gguf.Write(filepath.Join(dir, id+".gguf"), kvs, nil); err != nil {
			t.Fatal(err)
		}
	}
	ask := `{"model":"nova-q4_0","messages":[{"role":"user","content":"oi"}]}`
	if code, _ := tt.post(t, ask); code != 404 {
		t.Fatalf("antes de converter: %d", code)
	}
	convert("nova-q4_0")
	if code, body := tt.post(t, ask); code != 200 {
		t.Fatalf("depois de converter: %d %s", code, body)
	}
	if len(tt.opens) != 1 || tt.opens[0] != "nova-q4_0/llama" {
		t.Errorf("abriu %v", tt.opens)
	}
	convert("outra-q4_0")
	if b := list(); strings.Count(b, `"id":"outra-q4_0"`) != 1 || strings.Count(b, `"id":"nova-q4_0"`) != 1 {
		t.Error("a lista nao tem as duas convertidas uma vez cada")
	}
}
