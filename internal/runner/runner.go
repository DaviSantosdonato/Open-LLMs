// Package runner instala o llama.cpp e roda os modelos com ele, so na CPU.
package runner

import (
	"context"
	"fmt"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"

	"github.com/OpenWorld-lab/Open-LLMs/internal/catalog"
	"github.com/OpenWorld-lab/Open-LLMs/internal/fetch"
)

// Versao do llama.cpp fixada: todo mundo roda o mesmo binario.
const LlamaTag = "b13081"

// SHA-256 de cada pacote dessa versao: troque junto com LlamaTag.
var llamaSums = map[string]string{
	"macos-arm64.tar.gz":  "5c2e394ac68ce57f6cf63bedba3be205b6d9c7dcd19a71f5cc27b20581c17b86",
	"macos-x64.tar.gz":    "5ff74c0580d160dc450d01fa1edb55021d1d37c8f8e6b4c9636721cdedd02ea9",
	"ubuntu-arm64.tar.gz": "fd6606956e8b6bc0652dfb3c698afb743d013fc5d853cf46292bf0f4e98292ac",
	"ubuntu-x64.tar.gz":   "206fcd594b62718b1d28743e7b1d7a3a410adf82ada73dbc3b24bcf11328fffd",
	"win-cpu-arm64.zip":   "8e8b15454b5de6a169332ad33e44dd182415553dd9dc6f31e480d25e2ef30026",
	"win-cpu-x64.zip":     "c918b1e6ffba5e3b2356c84a23aeb219089f811c326dd8baf0055dd05b82417c",
}

type Runner struct{ Home string }

func (r Runner) BinDir() string   { return filepath.Join(r.Home, "bin", LlamaTag) }
func (r Runner) ModelDir() string { return filepath.Join(r.Home, "models") }

func exe(name string) string {
	if runtime.GOOS == "windows" {
		return name + ".exe"
	}
	return name
}

func (r Runner) ModelPath(m catalog.Model) string {
	if m.Path != "" {
		return m.Path
	}
	return filepath.Join(r.ModelDir(), filepath.FromSlash(m.Dir), filepath.FromSlash(m.File))
}

func (r Runner) HasModel(m catalog.Model) bool {
	_, err := os.Stat(r.ModelPath(m))
	return err == nil
}

// VisionPath e onde fica o arquivo de visao da IA. Leva o nome do arquivo da
// IA porque varios repositorios chamam o deles so de "mmproj-F16.gguf".
func (r Runner) VisionPath(m catalog.Model) string {
	if m.Path != "" {
		return m.VisionPath
	}
	return filepath.Join(r.ModelDir(), "visao", filepath.FromSlash(m.Dir), filepath.FromSlash(m.File))
}

func (r Runner) HasVision(m catalog.Model) bool {
	_, err := os.Stat(r.VisionPath(m))
	return err == nil
}

// RemoveModel apaga a IA do disco, com o arquivo de visao dela se houver. Uma
// IA que a pessoa trouxe tambem sai da lista; o arquivo dela, se ja estava
// neste PC, nao e apagado.
func (r Runner) RemoveModel(m catalog.Model) error {
	if m.Path != "" {
		return catalog.RemoveAdded(r.Home, m.ID)
	}
	if m.Added {
		for _, p := range []string{r.VisionPath(m), r.ModelPath(m)} {
			if err := os.Remove(p); err != nil && !os.IsNotExist(err) {
				return err
			}
		}
		return catalog.RemoveAdded(r.Home, m.ID)
	}
	if err := os.Remove(r.VisionPath(m)); err != nil && !os.IsNotExist(err) {
		return err
	}
	return os.Remove(r.ModelPath(m))
}

func (r Runner) HasEngine() bool {
	_, err := os.Stat(filepath.Join(r.BinDir(), exe("llama-server")))
	return err == nil
}

func asset() (string, error) {
	switch runtime.GOOS + "/" + runtime.GOARCH {
	case "windows/amd64":
		return "win-cpu-x64.zip", nil
	case "windows/arm64":
		return "win-cpu-arm64.zip", nil
	case "linux/amd64":
		return "ubuntu-x64.tar.gz", nil
	case "linux/arm64":
		return "ubuntu-arm64.tar.gz", nil
	case "darwin/arm64":
		return "macos-arm64.tar.gz", nil
	case "darwin/amd64":
		return "macos-x64.tar.gz", nil
	}
	return "", fmt.Errorf("sistema %s/%s ainda nao suportado", runtime.GOOS, runtime.GOARCH)
}

// Versao do stable-diffusion.cpp, que cria imagens, e o SHA-256 dos pacotes.
const sdTag = "master-1288-addada6"

var sdPkgs = map[string][2]string{
	"windows/amd64": {"win-cpu-x64", "1b4df16a19a3ad21e327b58f4ef087cde297f7928835be262f0dde601d6bc1f9"},
	"linux/amd64":   {"Linux-Ubuntu-24.04-x86_64", "919569945b991605dd33465ed0fad4223017cf2f2eed53d2ee2895b97a9981cd"},
}

func (r Runner) sdDir() string { return filepath.Join(r.Home, "bin", "sd-"+sdTag) }

// SDServer monta o comando do programa que cria imagens.
func (r Runner) SDServer(args ...string) *exec.Cmd {
	cmd := exec.Command(filepath.Join(r.sdDir(), exe("sd-server")), args...)
	cmd.Dir = r.sdDir()
	cmd.Env = append(os.Environ(), "LD_LIBRARY_PATH="+r.sdDir())
	return cmd
}

// InstallSDCtx baixa e extrai o stable-diffusion.cpp, se faltar.
func (r Runner) InstallSDCtx(ctx context.Context, prog fetch.Progress) error {
	if _, err := os.Stat(filepath.Join(r.sdDir(), exe("sd-server"))); err == nil {
		return nil
	}
	pkg, ok := sdPkgs[runtime.GOOS+"/"+runtime.GOARCH]
	if !ok {
		return fmt.Errorf("criar imagens ainda nao funciona neste sistema (%s/%s)", runtime.GOOS, runtime.GOARCH)
	}
	name := "sd-master-" + sdTag[len(sdTag)-7:] + "-bin-" + pkg[0] + ".zip"
	zip := filepath.Join(r.Home, name)
	if err := fetch.DownloadSum(ctx, "https://github.com/leejet/stable-diffusion.cpp/releases/download/"+sdTag+"/"+name, zip, pkg[1], prog); err != nil {
		return err
	}
	defer os.Remove(zip)
	// extrai do lado e troca no fim: parado no meio, nao fica pela metade
	tmp := r.sdDir() + ".novo"
	os.RemoveAll(tmp)
	if err := fetch.ExtractBinaries(zip, tmp, exe("sd-server")); err != nil {
		return err
	}
	// nos Xeons novos, esta variante ficou varias vezes mais lenta que a outra
	os.Remove(filepath.Join(tmp, "libggml-cpu-sapphirerapids.so"))
	return os.Rename(tmp, r.sdDir())
}

// InstallEngine baixa e extrai o llama.cpp, se ainda nao estiver instalado.
func (r Runner) InstallEngine(prog fetch.Progress) error {
	return r.InstallEngineCtx(context.Background(), prog)
}

// InstallEngineCtx e o InstallEngine que da para cancelar.
func (r Runner) InstallEngineCtx(ctx context.Context, prog fetch.Progress) error {
	if r.HasEngine() {
		return nil
	}
	a, err := asset()
	if err != nil {
		return err
	}
	name := fmt.Sprintf("llama-%s-bin-%s", LlamaTag, a)
	url := fmt.Sprintf("https://github.com/ggml-org/llama.cpp/releases/download/%s/%s", LlamaTag, name)
	pkg := filepath.Join(r.Home, name)
	if err := fetch.DownloadSum(ctx, url, pkg, llamaSums[a], prog); err != nil {
		return err
	}
	defer os.Remove(pkg)
	return fetch.ExtractBinaries(pkg, r.BinDir(), exe("llama-server"))
}

// hubFile e o endereco de um arquivo no Hugging Face.
func hubFile(repo, file string) string {
	u := url.URL{Path: "/" + repo + "/resolve/main/" + file}
	return catalog.HubURL + u.EscapedPath()
}

// InstallModel baixa o GGUF do modelo, se ainda nao estiver baixado.
func (r Runner) InstallModel(m catalog.Model, prog fetch.Progress) error {
	return r.InstallModelCtx(context.Background(), m, prog)
}

// InstallModelCtx e o InstallModel que da para cancelar.
func (r Runner) InstallModelCtx(ctx context.Context, m catalog.Model, prog fetch.Progress) error {
	if r.HasModel(m) {
		return nil
	}
	if m.Path != "" {
		return fmt.Errorf("o arquivo de %s nao esta mais em %s", m.Label, m.Path)
	}
	if m.Local {
		return fmt.Errorf("o arquivo de %s sumiu; converta de novo com open-llms converter", m.Label)
	}
	url := hubFile(m.Repo, m.File)
	return fetch.DownloadCtx(ctx, url, r.ModelPath(m), prog)
}

// InstallVisionCtx baixa o arquivo de visao da IA, se ainda nao estiver baixado.
func (r Runner) InstallVisionCtx(ctx context.Context, m catalog.Model, prog fetch.Progress) error {
	if !m.Sees() {
		return fmt.Errorf("%s so le texto", m.Label)
	}
	if r.HasVision(m) {
		return nil
	}
	if m.Vision == "" {
		return fmt.Errorf("o arquivo de visao de %s nao esta mais em %s", m.Label, m.VisionPath)
	}
	url := hubFile(m.Repo, m.Vision)
	return fetch.DownloadCtx(ctx, url, r.VisionPath(m), prog)
}

func (r Runner) args(m catalog.Model, ramGB float64, vision bool) []string {
	a := []string{"-m", r.ModelPath(m), "-c", fmt.Sprint(r.CtxFor(m, ramGB, vision)), "-ngl", "0", "--jinja"}
	if vision {
		a = append(a, "--mmproj", r.VisionPath(m), "--no-mmproj-offload")
	}
	return a
}

func run(path string, args []string) error {
	cmd := exec.Command(path, args...)
	cmd.Stdin, cmd.Stdout, cmd.Stderr = os.Stdin, os.Stdout, os.Stderr
	return cmd.Run()
}

// Chat abre o chat do llama.cpp no proprio terminal.
func (r Runner) Chat(m catalog.Model, ramGB float64) error {
	return run(filepath.Join(r.BinDir(), exe("llama-cli")), r.args(m, ramGB, false))
}

// Quando o limite de raciocinio acaba, esta frase (a que a Qwen treinou) fecha
// o assunto. Sem ela, a IA segue pensando em ingles no meio da resposta.
const thinkEnd = "\n\nConsidering the limited time by the user, I have to give the solution based on the thinking directly now.\n"

// sameSite: so a pagina do proprio llama.cpp fala com ele pelo navegador. O
// padrao dele deixa qualquer site aberto ler e usar a IA deste PC.
var sameSite = []string{"--cors-origins", "localhost"}

// serverArgs junta o endereco e o limite de memoria para as conversas de antes.
// Sem esse limite o llama-server guarda ate 8 GB delas, fora a IA: num PC de
// 16 GB, o sistema acaba matando o programa. Aqui e 1/16 da memoria.
func (r Runner) serverArgs(m catalog.Model, ramGB float64, port int, vision bool) []string {
	cache := min(max(int(ramGB*1024/16), 256), 8192)
	return append(r.args(m, ramGB, vision), "--cache-ram", fmt.Sprint(cache),
		"--reasoning-budget-message", thinkEnd,
		"--host", "127.0.0.1", "--port", fmt.Sprint(port))
}

// ServerCommand monta o llama-server (sem iniciar), para rodar em segundo
// plano. Com vision, ele tambem entende imagens.
func (r Runner) ServerCommand(m catalog.Model, ramGB float64, port int, vision bool) *exec.Cmd {
	return r.Server(r.serverArgs(m, ramGB, port, vision)...)
}

// Server monta o llama-server com estas opcoes (sem iniciar).
func (r Runner) Server(args ...string) *exec.Cmd {
	return exec.Command(filepath.Join(r.BinDir(), exe("llama-server")), append(args, sameSite...)...)
}

// Serve sobe a interface web + API compativel com OpenAI.
func (r Runner) Serve(m catalog.Model, ramGB float64, port int) error {
	return run(filepath.Join(r.BinDir(), exe("llama-server")), append(r.serverArgs(m, ramGB, port, false), sameSite...))
}
