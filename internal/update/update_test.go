package update

import (
	"crypto/sha256"
	"encoding/hex"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"testing"
)

func TestNewer(t *testing.T) {
	cases := []struct {
		a, b string
		want bool
	}{
		{"v0.6.1", "v0.6.0", true},
		{"v0.10.0", "v0.9.9", true},
		{"v1.0.0", "v0.99.99", true},
		{"v0.6.0", "v0.6.0", false},
		{"v0.5.9", "v0.6.0", false},
		{"v0.6.1", "dev", false},
		{"lixo", "v0.1.0", false},
	}
	for _, c := range cases {
		if got := Newer(c.a, c.b); got != c.want {
			t.Errorf("Newer(%q, %q) = %v", c.a, c.b, got)
		}
	}
}

// Simula o GitLab: /-/releases/permalink/latest redireciona para a tag, e os
// arquivos ficam em /-/releases/<tag>/downloads/, que redireciona de novo.
func fakeGitLab(t *testing.T, tag string, bin []byte, sumOK bool) {
	h := sha256.Sum256(bin)
	s := hex.EncodeToString(h[:])
	if !sumOK {
		s = "00" + s[2:]
	}
	mux := http.NewServeMux()
	mux.HandleFunc("/r/x/-/releases/permalink/latest", func(w http.ResponseWriter, r *http.Request) {
		http.Redirect(w, r, "/r/x/-/releases/"+tag, http.StatusFound)
	})
	mux.HandleFunc("/r/x/-/releases/"+tag+"/downloads/SHA256SUMS.txt", func(w http.ResponseWriter, r *http.Request) {
		w.Write([]byte("abc  outro-arquivo\n" + s + "  " + Asset() + "\n"))
	})
	mux.HandleFunc("/r/x/-/releases/"+tag+"/downloads/"+Asset(), func(w http.ResponseWriter, r *http.Request) {
		http.Redirect(w, r, "/pacotes/"+Asset(), http.StatusFound)
	})
	mux.HandleFunc("/pacotes/"+Asset(), func(w http.ResponseWriter, r *http.Request) {
		w.Write(bin)
	})
	srv := httptest.NewServer(mux)
	t.Cleanup(srv.Close)
	oldBase, oldRepo, oldGitHub := Base, Repo, GitHubBase
	Base, Repo, GitHubBase = srv.URL, "r/x", ""
	t.Cleanup(func() { Base, Repo, GitHubBase = oldBase, oldRepo, oldGitHub })
}

func TestInstall(t *testing.T) {
	bin := []byte("executavel novo")
	fakeGitLab(t, "v9.9.9", bin, true)
	tag, err := Latest()
	if err != nil || tag != "v9.9.9" {
		t.Fatalf("Latest = %q, %v", tag, err)
	}
	exe := filepath.Join(t.TempDir(), "open-llms.exe")
	os.WriteFile(exe, []byte("velho"), 0o755)
	if err := Install(tag, exe, nil); err != nil {
		t.Fatal(err)
	}
	if got, _ := os.ReadFile(exe); string(got) != string(bin) {
		t.Fatalf("executavel = %q", got)
	}
	if _, err := os.Stat(exe + ".new"); err == nil {
		t.Error("sobrou o .new")
	}
}

func TestInstallRecusaArquivoErrado(t *testing.T) {
	fakeGitLab(t, "v9.9.9", []byte("adulterado"), false)
	exe := filepath.Join(t.TempDir(), "open-llms.exe")
	os.WriteFile(exe, []byte("velho"), 0o755)
	if err := Install("v9.9.9", exe, nil); err == nil {
		t.Fatal("aceitou arquivo com SHA256 errado")
	}
	if got, _ := os.ReadFile(exe); string(got) != "velho" {
		t.Fatalf("mexeu no executavel: %q", got)
	}
}

func TestApplyIgnoraDev(t *testing.T) {
	if v, err := Apply("dev", nil); v != "" || err != nil {
		t.Fatalf("Apply(dev) = %q, %v", v, err)
	}
}

// Um redirecionamento para outra pagina (login, projeto fechado) nao e versao.
func TestLatestRecusaRespostaEstranha(t *testing.T) {
	for _, dest := range []string{"/users/sign_in", "/r/x/-/releases/", "/r/x/-/releases/../../outro"} {
		srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			w.Header().Set("Location", dest)
			w.WriteHeader(http.StatusFound)
		}))
		oldBase, oldGitHub := Base, GitHubBase
		Base, GitHubBase = srv.URL, ""
		tag, err := Latest()
		Base, GitHubBase = oldBase, oldGitHub
		srv.Close()
		if err == nil {
			t.Errorf("%s virou a versao %q", dest, tag)
		}
	}
}

// O GitHub entra quando tem versao mais nova ou quando o GitLab esta fora do ar.
func TestGitHubTambemVale(t *testing.T) {
	bin := []byte("do github")
	h := sha256.Sum256(bin)
	mux := http.NewServeMux()
	mux.HandleFunc("/g/h/releases/latest", func(w http.ResponseWriter, r *http.Request) {
		http.Redirect(w, r, "/g/h/releases/tag/v9.9.10", http.StatusFound)
	})
	mux.HandleFunc("/g/h/releases/download/v9.9.10/SHA256SUMS.txt", func(w http.ResponseWriter, r *http.Request) {
		w.Write([]byte(hex.EncodeToString(h[:]) + "  " + Asset() + "\n"))
	})
	mux.HandleFunc("/g/h/releases/download/v9.9.10/"+Asset(), func(w http.ResponseWriter, r *http.Request) { w.Write(bin) })
	hub := httptest.NewServer(mux)
	defer hub.Close()
	oldRepos := GitHubRepos
	defer func() { GitHubRepos = oldRepos }()

	for _, c := range []struct{ lab, want string }{{"v9.9.9", "v9.9.10"}, {"v9.9.11", "v9.9.11"}, {"", "v9.9.10"}} {
		fakeGitLab(t, c.lab, []byte("do gitlab"), true)
		if c.lab == "" {
			Repo = "r/fora-do-ar"
		}
		// a primeira conta esta fora do ar: vale a segunda
		GitHubBase, GitHubRepos = hub.URL, []string{"suspensa/h", "g/h"}
		tag, err := Latest()
		if err != nil || tag != c.want {
			t.Fatalf("GitLab em %q: Latest = %q, %v", c.lab, tag, err)
		}
		dest := filepath.Join(t.TempDir(), "novo")
		if err := Fetch(tag, Asset(), dest, nil); err != nil {
			t.Fatal(err)
		}
		want := "do github"
		if tag == "v9.9.11" {
			want = "do gitlab"
		}
		if got, _ := os.ReadFile(dest); string(got) != want {
			t.Fatalf("baixou %q, queria %q", got, want)
		}
	}
}
