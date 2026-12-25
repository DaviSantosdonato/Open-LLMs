package catalog

import (
	"encoding/json"
	"errors"
	"fmt"
	"math"
	"os"
	"path"
	"path/filepath"
	"regexp"
	"strings"
	"sync"

	"github.com/OpenWorld-lab/Open-LLMs/gguf"
)

// mu protege Models depois que o servidor ja esta atendendo: a lista cresce e
// encolhe com o app aberto. Quem escreve troca a lista por uma copia.
var mu sync.RWMutex

// All e a lista de agora; quem recebe pode ler sem trava.
func All() []Model {
	mu.RLock()
	defer mu.RUnlock()
	return Models
}

// Added e uma IA que a pessoa trouxe: um arquivo deste PC (Path, que fica
// onde esta) ou um arquivo de um repositorio do Hugging Face.
type Added struct {
	ID       string  `json:"id"`
	Label    string  `json:"nome"`
	Path     string  `json:"caminho,omitempty"`
	Vision   string  `json:"visao,omitempty"` // caminho neste PC, ou nome no repositorio
	Repo     string  `json:"repo,omitempty"`
	File     string  `json:"arquivo,omitempty"`
	SizeGB   float64 `json:"gb"`
	VisionGB float64 `json:"gb_visao,omitempty"`
}

func addedPath(home string) string { return filepath.Join(home, "minhas-ias.json") }

func readAdded(home string) ([]Added, error) {
	b, err := os.ReadFile(addedPath(home))
	if os.IsNotExist(err) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	var list []Added
	if err := json.Unmarshal(b, &list); err != nil {
		return nil, fmt.Errorf("%s esta estragado: %w", addedPath(home), err)
	}
	return list, nil
}

func writeAdded(home string, list []Added) error {
	b, err := json.MarshalIndent(list, "", "  ")
	if err != nil {
		return err
	}
	if err := os.MkdirAll(home, 0o755); err != nil {
		return err
	}
	tmp := addedPath(home) + ".tmp"
	if err := os.WriteFile(tmp, b, 0o644); err != nil {
		return err
	}
	return os.Rename(tmp, addedPath(home))
}

func (a Added) model() Model {
	m := Model{ID: a.ID, Family: LocalFamily, Label: a.Label, SizeGB: a.SizeGB, VisionGB: a.VisionGB, Added: true}
	if a.Path != "" {
		m.Path, m.VisionPath, m.Local = a.Path, a.Vision, true
		m.Strong = "Sua, do arquivo " + filepath.Base(a.Path) + "."
		m.OwnMotor = MotorFile(a.Path)
		return m
	}
	m.Repo, m.File, m.Vision = a.Repo, a.File, a.Vision
	m.Dir = "hf/" + a.Repo
	m.Strong = "Sua, do Hugging Face: " + a.Repo + "."
	return m
}

// LoadAdded acrescenta a Models as IAs que a pessoa trouxe.
func LoadAdded(home string) error {
	list, err := readAdded(home)
	if err != nil {
		return err
	}
	mu.Lock()
	defer mu.Unlock()
	for _, a := range list {
		if a.ID != "" && index(a.ID) < 0 {
			Models = append(Models[:len(Models):len(Models)], a.model())
		}
	}
	return nil
}

var badID = regexp.MustCompile(`[^a-z0-9._-]+`)

func gb(n int64) float64 { return math.Round(float64(n)/(1<<30)*100) / 100 }

// split e o nome de um GGUF partido em varios arquivos.
var split = regexp.MustCompile(`-\d{5}-of-\d{5}\.gguf$`)

// IsVisionFile diz, pelo nome, se e o arquivo de visao de outra IA.
func IsVisionFile(name string) bool {
	return strings.Contains(strings.ToLower(path.Base(filepath.ToSlash(name))), "mmproj")
}

// Usable diz, pelo nome, se o arquivo e uma IA inteira num GGUF so.
func Usable(name string) bool {
	return strings.HasSuffix(strings.ToLower(name), ".gguf") && !IsVisionFile(name) && !split.MatchString(name)
}

// AddFile traz um GGUF deste PC. O arquivo fica onde esta. vision e o arquivo
// de visao; vazio, procura um ao lado quando nao ha duvida de quem e.
func AddFile(home, file, vision string) (Model, error) {
	file, err := filepath.Abs(file)
	if err != nil {
		return Model{}, err
	}
	if split.MatchString(file) {
		return Model{}, errors.New("esta IA esta partida em varios arquivos; escolha uma versao em um arquivo so")
	}
	name, err := checkGGUF(file, false)
	if err != nil {
		return Model{}, err
	}
	if vision == "" {
		vision = visionBeside(file)
	}
	a := Added{Label: name, Path: file}
	st, err := os.Stat(file)
	if err != nil {
		return Model{}, err
	}
	a.SizeGB = gb(st.Size())
	if vision != "" {
		if vision, err = filepath.Abs(vision); err != nil {
			return Model{}, err
		}
		if _, err := checkGGUF(vision, true); err != nil {
			return Model{}, err
		}
		vs, err := os.Stat(vision)
		if err != nil {
			return Model{}, err
		}
		a.Vision, a.VisionGB = vision, gb(vs.Size())
	}
	return add(home, a, strings.TrimSuffix(filepath.Base(file), filepath.Ext(file)))
}

// checkGGUF abre o arquivo e devolve o nome da IA. vision diz qual dos dois
// tipos de arquivo se espera.
func checkGGUF(file string, vision bool) (string, error) {
	g, err := gguf.Open(file)
	if err != nil {
		return "", fmt.Errorf("%s nao e um arquivo GGUF inteiro: %w", filepath.Base(file), err)
	}
	defer g.Close()
	isVision := g.String("general.architecture") == "clip"
	switch {
	case isVision && !vision:
		return "", errors.New("este e o arquivo de visao de uma IA (mmproj), nao a IA: escolha o outro GGUF")
	case !isVision && vision:
		return "", errors.New("o arquivo de visao precisa ser um mmproj")
	}
	if n := strings.TrimSpace(g.String("general.name")); n != "" {
		return n, nil
	}
	return strings.TrimSuffix(filepath.Base(file), filepath.Ext(file)), nil
}

// visionBeside acha o mmproj da pasta, se nela so houver uma IA e um mmproj.
func visionBeside(file string) string {
	entries, err := os.ReadDir(filepath.Dir(file))
	if err != nil {
		return ""
	}
	models, found := 0, ""
	for _, e := range entries {
		if !strings.HasSuffix(strings.ToLower(e.Name()), ".gguf") {
			continue
		}
		if !IsVisionFile(e.Name()) {
			models++
		} else if found != "" {
			return ""
		} else {
			found = e.Name()
		}
	}
	if models != 1 || found == "" {
		return ""
	}
	return filepath.Join(filepath.Dir(file), found)
}

var repoName = regexp.MustCompile(`^[A-Za-z0-9_][\w.-]*/[A-Za-z0-9_][\w.-]*$`)

// ValidRepo diz se r tem a forma dono/nome.
func ValidRepo(r string) bool { return repoName.MatchString(r) && !strings.Contains(r, "..") }

// AddRepo traz uma IA do Hugging Face; ela baixa na primeira conversa.
func AddRepo(home, repo, file string, size int64, vision string, visionSize int64) (Model, error) {
	if !ValidRepo(repo) {
		return Model{}, fmt.Errorf("%q nao e um repositorio do Hugging Face (dono/nome)", repo)
	}
	for _, f := range []string{file, vision} {
		if f != "" && (path.Clean(f) != f || path.IsAbs(f) || strings.HasPrefix(f, "..") || strings.ContainsAny(f, `\:`)) {
			return Model{}, fmt.Errorf("nome de arquivo invalido: %q", f)
		}
	}
	if !Usable(file) {
		return Model{}, errors.New("escolha um arquivo .gguf inteiro (sem ser mmproj nem partido em varios)")
	}
	base := strings.TrimSuffix(path.Base(file), path.Ext(file))
	return add(home, Added{Label: base, Repo: repo, File: file, Vision: vision, SizeGB: gb(size), VisionGB: gb(visionSize)}, base)
}

func add(home string, a Added, base string) (Model, error) {
	mu.Lock()
	defer mu.Unlock()
	list, err := readAdded(home)
	if err != nil {
		return Model{}, err
	}
	for i, x := range list { // a mesma IA de novo: so atualiza a visao
		if x.Path == a.Path && x.Repo == a.Repo && x.File == a.File {
			a.ID = x.ID
			list[i] = a
			return save(home, list, a)
		}
	}
	base = strings.Trim(badID.ReplaceAllString(strings.ToLower(base), "-"), "-.")
	if base == "" {
		base = "minha-ia"
	}
	a.ID = base
	for n := 2; index(a.ID) >= 0; n++ {
		a.ID = fmt.Sprintf("%s-%d", base, n)
	}
	return save(home, append(list, a), a)
}

func save(home string, list []Added, a Added) (Model, error) {
	if err := writeAdded(home, list); err != nil {
		return Model{}, err
	}
	m := a.model()
	next := append([]Model(nil), Models...)
	if i := index(a.ID); i >= 0 {
		next[i] = m
	} else {
		next = append(next, m)
	}
	Models = next
	return m, nil
}

// RemoveAdded tira a IA da lista. Nao apaga arquivo nenhum.
func RemoveAdded(home, id string) error {
	mu.Lock()
	defer mu.Unlock()
	list, err := readAdded(home)
	if err != nil {
		return err
	}
	keep := list[:0]
	for _, a := range list {
		if a.ID != id {
			keep = append(keep, a)
		}
	}
	if err := writeAdded(home, keep); err != nil {
		return err
	}
	if i := index(id); i >= 0 && Models[i].Added {
		Models = append(append([]Model(nil), Models[:i]...), Models[i+1:]...)
	}
	return nil
}
