package catalog

import (
	"context"
	"encoding/binary"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"testing"
)

// writeGGUF grava um GGUF minimo, so com textos no cabecalho.
func writeGGUF(t *testing.T, path string, kv map[string]string) {
	t.Helper()
	b := []byte("GGUF")
	u32 := func(n int) { b = binary.LittleEndian.AppendUint32(b, uint32(n)) }
	u64 := func(n int) { b = binary.LittleEndian.AppendUint64(b, uint64(n)) }
	str := func(s string) { u64(len(s)); b = append(b, s...) }
	u32(3)
	u64(0)
	u64(len(kv))
	for k, v := range kv {
		str(k)
		u32(8)
		str(v)
	}
	for len(b)%32 != 0 {
		b = append(b, 0)
	}
	if err := os.WriteFile(path, b, 0o644); err != nil {
		t.Fatal(err)
	}
}

func TestIASDaPessoa(t *testing.T) {
	old := Models
	defer func() { Models = old }()
	home, dir := t.TempDir(), t.TempDir()
	file, vis := filepath.Join(dir, "Minha IA.gguf"), filepath.Join(dir, "mmproj-F16.gguf")
	writeGGUF(t, file, map[string]string{"general.architecture": "outra", "general.name": "Minha"})
	writeGGUF(t, vis, map[string]string{"general.architecture": "clip"})
	m, err := AddFile(home, file, "")
	if err != nil {
		t.Fatal(err)
	}
	if m.ID != "minha-ia" || m.Label != "Minha" || m.Path != file || m.VisionPath != vis || !m.Sees() || m.OwnMotor {
		t.Fatalf("%+v", m)
	}
	if again, err := AddFile(home, file, ""); err != nil || again.ID != m.ID || len(Models) != len(old)+1 {
		t.Fatalf("o mesmo arquivo duas vezes: %+v %v", again, err)
	}
	if _, err := AddFile(home, vis, ""); err == nil {
		t.Fatal("aceitou o arquivo de visao como IA")
	}
	os.WriteFile(filepath.Join(dir, "x.gguf"), []byte("nada"), 0o644)
	if _, err := AddFile(home, filepath.Join(dir, "x.gguf"), ""); err == nil {
		t.Fatal("aceitou um arquivo estragado")
	}
	for _, f := range []string{"../a.gguf", "/a.gguf", `a\b.gguf`, "a-00001-of-00002.gguf", "mmproj-a.gguf", "a.bin"} {
		if _, err := AddRepo(home, "dono/repo", f, 1, "", 0); err == nil {
			t.Error("aceitou", f)
		}
	}
	r, err := AddRepo(home, "dono/repo", "qwen3-4b.gguf", 1<<30, "", 0)
	if err != nil || r.ID != "qwen3-4b-2" { // o nome ja e de uma IA do catalogo
		t.Fatalf("%+v %v", r, err)
	}
	Models = old // o app abriu de novo
	if err := LoadAdded(home); err != nil {
		t.Fatal(err)
	}
	if _, ok := ByID("minha-ia"); !ok || len(Models) != len(old)+2 {
		t.Fatal("as IAs da pessoa nao voltaram")
	}
	if err := RemoveAdded(home, "minha-ia"); err != nil {
		t.Fatal(err)
	}
	if _, ok := ByID("minha-ia"); ok {
		t.Fatal("continuou na lista")
	}
	if _, err := os.Stat(file); err != nil {
		t.Fatal("apagou o arquivo da pessoa")
	}
}

func TestArquivosDoHub(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Write([]byte(`[{"type":"file","path":"IA-Q8_0.gguf","size":3000000000},{"type":"file","path":"IA-Q4.gguf","size":1500000000},
		{"type":"file","path":"mmproj-F16.gguf","size":9},{"type":"file","path":"mmproj-Q8_0.gguf","size":5},{"type":"file","path":"g-00001-of-00003.gguf","size":1},{"type":"file","path":"LEIA.md","size":1}]`))
	}))
	defer srv.Close()
	old := HubURL
	HubURL = srv.URL
	defer func() { HubURL = old }()
	f, v, err := HubFiles(context.Background(), "dono/repo", 16)
	if err != nil || len(f) != 2 || f[0].Name != "IA-Q4.gguf" || v.Name != "mmproj-Q8_0.gguf" {
		t.Fatalf("%+v %+v %v", f, v, err)
	}
	if _, _, err := HubFiles(context.Background(), "../../x", 16); err == nil {
		t.Fatal("aceitou um repositorio invalido")
	}
}
