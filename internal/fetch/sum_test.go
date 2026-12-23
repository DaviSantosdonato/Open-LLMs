package fetch

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"testing"
	"time"
)

func TestConfereOArquivoBaixado(t *testing.T) {
	good, calls := []byte("arquivo inteiro"), 0
	h := sha256.Sum256(good)
	sum := hex.EncodeToString(h[:])
	mux := http.NewServeMux()
	// como o Hugging Face: o SHA-256 vem na resposta que manda para o CDN
	mux.HandleFunc("/hf", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("X-Linked-Etag", `"`+sum+`"`)
		http.Redirect(w, r, "/cdn", 302)
	})
	mux.HandleFunc("/cdn", func(w http.ResponseWriter, r *http.Request) {
		if calls++; calls == 1 {
			w.Write([]byte("arquivo trocado"))
			return
		}
		w.Write(good)
	})
	mux.HandleFunc("/ruim", func(w http.ResponseWriter, r *http.Request) { w.Write([]byte("outro")) })
	srv := httptest.NewServer(mux)
	defer srv.Close()
	dest := filepath.Join(t.TempDir(), "a.gguf")
	if err := Download(srv.URL+"/hf", dest, nil); err != nil {
		t.Fatal(err)
	}
	if b, _ := os.ReadFile(dest); string(b) != string(good) || calls != 2 {
		t.Fatalf("ficou %q depois de %d downloads; o estragado tinha que ser baixado de novo", b, calls)
	}
	ctx, cancel := context.WithTimeout(context.Background(), time.Second)
	defer cancel()
	bad := dest + "2"
	if err := DownloadSum(ctx, srv.URL+"/ruim", bad, sum, nil); err == nil {
		t.Fatal("aceitou um arquivo diferente do original")
	}
	if _, err := os.Stat(bad); !errors.Is(err, os.ErrNotExist) {
		t.Fatal("guardou o arquivo estragado")
	}
}
