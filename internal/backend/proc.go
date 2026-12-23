package backend

import (
	"errors"
	"fmt"
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"time"

	"github.com/OpenWorld-lab/Open-LLMs/internal/runner"
)

// proc e um llama-server rodando em segundo plano.
type proc struct {
	cmd  *exec.Cmd
	port int
	done chan struct{}
}

func (p *proc) URL() string { return fmt.Sprintf("http://127.0.0.1:%d", p.port) }

// Alive diz se o programa continua rodando.
func (p *proc) Alive() bool {
	select {
	case <-p.done:
		return false
	default:
		return true
	}
}

func (p *proc) Close() {
	if p.cmd.Process != nil {
		p.cmd.Process.Kill()
		select {
		case <-p.done:
		case <-time.After(3 * time.Second):
		}
	}
}

// startServer liga o programa e espera a IA carregar.
func startServer(r runner.Runner, cmd *exec.Cmd, port int, log, ready string) (*proc, error) {
	os.MkdirAll(filepath.Join(r.Home, "logs"), 0o755)
	logPath := filepath.Join(r.Home, "logs", log)
	if f, err := os.Create(logPath); err == nil {
		cmd.Stdout, cmd.Stderr = f, f
		defer f.Close() // o programa ja tem a copia dele
	}
	if err := cmd.Start(); err != nil {
		return nil, err
	}
	p := &proc{cmd: cmd, port: port, done: make(chan struct{})}
	go func() { cmd.Wait(); close(p.done) }()
	deadline := time.Now().Add(15 * time.Minute)
	for time.Now().Before(deadline) {
		select {
		case <-p.done:
			return nil, fmt.Errorf("o llama.cpp nao conseguiu abrir a IA%s (detalhes em %s)", loadError(logPath), logPath)
		case <-time.After(200 * time.Millisecond):
		}
		resp, err := http.Get(p.URL() + ready)
		if err == nil {
			resp.Body.Close()
			if resp.StatusCode == 200 {
				return p, nil
			}
		}
	}
	p.Close()
	return nil, errors.New("o modelo demorou demais para carregar")
}

// Helper e uma IA pequena que ajuda a principal (achar trechos, ouvir,
// falar...), num llama-server so dela.
type Helper struct{ *proc }

// StartHelper liga a ajudante com estas opcoes do llama-server.
func StartHelper(r runner.Runner, name string, args ...string) (*Helper, error) {
	port, err := anyPort()
	if err != nil {
		return nil, err
	}
	p, err := startServer(r, r.Server(append(args, "--host", "127.0.0.1", "--port", fmt.Sprint(port))...), port, name+".log", "/health")
	if err != nil {
		return nil, err
	}
	return &Helper{p}, nil
}

// StartPainter liga o stable-diffusion.cpp com esta IA de imagem.
func StartPainter(r runner.Runner, model, vae string) (*Helper, error) {
	port, err := anyPort()
	if err != nil {
		return nil, err
	}
	cmd := r.SDServer("-m", model, "--taesd", vae, "--listen-ip", "127.0.0.1", "--listen-port", fmt.Sprint(port))
	p, err := startServer(r, cmd, port, "desenhar.log", "/sdcpp/v1/capabilities")
	if err != nil {
		return nil, err
	}
	return &Helper{p}, nil
}

func anyPort() (int, error) {
	l, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		return 0, err
	}
	defer l.Close()
	return l.Addr().(*net.TCPAddr).Port, nil
}
