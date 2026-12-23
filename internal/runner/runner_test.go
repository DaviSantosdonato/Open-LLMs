package runner

import (
	"os"
	"path/filepath"
	"slices"
	"testing"

	"github.com/OpenWorld-lab/Open-LLMs/internal/catalog"
)

func TestArquivoDeVisao(t *testing.T) {
	r := Runner{Home: t.TempDir()}
	a := catalog.Model{ID: "a", File: "a.gguf", Vision: "mmproj-F16.gguf"}
	b := catalog.Model{ID: "b", File: "b.gguf", Vision: "mmproj-F16.gguf"}
	if r.VisionPath(a) == r.VisionPath(b) {
		t.Fatal("duas IAs com o mesmo arquivo de visao no disco")
	}
	for _, p := range []string{r.ModelPath(a), r.VisionPath(a), r.ModelPath(b)} {
		os.MkdirAll(filepath.Dir(p), 0o755)
		os.WriteFile(p, []byte("x"), 0o644)
	}
	if args := r.ServerCommand(a, 16, 1, false).Args; slices.Contains(args, "--mmproj") {
		t.Errorf("so texto nao usa a visao: %v", args)
	}
	args := r.ServerCommand(a, 16, 1, true).Args
	if i := slices.Index(args, "--mmproj"); i < 0 || args[i+1] != r.VisionPath(a) {
		t.Errorf("faltou a visao: %v", args)
	}
	// apagar leva a visao junto, e funciona em quem nao tem
	for _, m := range []catalog.Model{a, b} {
		if err := r.RemoveModel(m); err != nil || r.HasModel(m) || r.HasVision(m) {
			t.Errorf("apagar %s: %v", m.ID, err)
		}
	}
}
