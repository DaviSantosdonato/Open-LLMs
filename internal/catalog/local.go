package catalog

import (
	"os"
	"path/filepath"
	"sort"
	"strings"

	"github.com/OpenWorld-lab/Open-LLMs/gguf"
	"github.com/OpenWorld-lab/Open-LLMs/tokenizer"
)

// LocalDir e a subpasta de models com as IAs convertidas pelo usuario.
const LocalDir = "convertidas"

// LocalFamily e o nome do grupo dessas IAs no seletor.
const LocalFamily = "Suas IAs"

// arquiteturas que o motor proprio roda
var motorArchs = map[string]bool{"gemma4": true, "llama": true, "qwen2": true, "qwen3": true, "phi3": true, "nemotron_h": true}

// LoadLocal acrescenta a Models as IAs convertidas que estao em modelDir/convertidas.
// Pode ser chamada de novo a qualquer hora: so entra o que ainda nao esta na lista.
func LoadLocal(modelDir string) {
	mu.Lock()
	defer mu.Unlock()
	// numa copia: quem pegou a lista com All continua lendo a antiga
	next, changed := append([]Model(nil), Models...), false
	defer func() {
		if changed {
			Models = next
		}
	}()
	paths, _ := filepath.Glob(filepath.Join(modelDir, LocalDir, "*.gguf"))
	sort.Strings(paths)
	for _, p := range paths {
		st, err := os.Stat(p)
		if err != nil {
			continue
		}
		id := strings.TrimSuffix(filepath.Base(p), ".gguf")
		if i := index(id); i >= 0 {
			here := filepath.ToSlash(filepath.Join(LocalDir, filepath.Base(p)))
			if next[i].Family == RemoteFamily && next[i].File != here {
				// voce mesmo publicou: usa o arquivo que ja esta aqui em vez de baixar de novo
				next[i].File, changed = here, true
			}
			continue
		}
		label, own := id, false
		if g, err := gguf.Open(p); err == nil {
			if n := g.String("general.name"); n != "" {
				label = n
			}
			own = motorRuns(g)
			g.Close()
		} else {
			continue // arquivo quebrado ou pela metade
		}
		changed = true
		next = append(next, Model{
			ID: id, Family: LocalFamily, Label: label,
			File:   filepath.ToSlash(filepath.Join(LocalDir, filepath.Base(p))),
			SizeGB: float64(st.Size()) / (1 << 30),
			Strong: "Sua, do arquivo " + filepath.Base(p) + ".", OwnMotor: own, Local: true,
		})
	}
}

// motorRuns diz se o motor proprio roda esse arquivo: a arquitetura e o
// tokenizador (Mistral antigo e Gemma 2/3 vao pelo llama.cpp).
func motorRuns(g *gguf.File) bool {
	if !motorArchs[g.String("general.architecture")] {
		return false
	}
	_, err := tokenizer.New(g)
	return err == nil
}

// MotorFile diz se o motor proprio roda o arquivo GGUF em path.
func MotorFile(path string) bool {
	g, err := gguf.Open(path)
	if err != nil {
		return false
	}
	defer g.Close()
	return motorRuns(g)
}

func index(id string) int {
	for i, m := range Models {
		if m.ID == id {
			return i
		}
	}
	return -1
}
