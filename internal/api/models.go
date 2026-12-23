package api

import (
	"context"
	"encoding/json"
	"net/http"
	"strings"

	"github.com/OpenWorld-lab/Open-LLMs/internal/catalog"
)

// addModel traz uma IA que nao esta no catalogo: um GGUF deste PC (caminho)
// ou um arquivo de um repositorio do Hugging Face (repo e arquivo).
func (s *Server) addModel(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Path   string `json:"caminho"`
		Vision string `json:"visao"`
		Repo   string `json:"repo"`
		File   string `json:"arquivo"`
	}
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 1<<20)).Decode(&req); err != nil {
		fail(w, 400, "pedido invalido: "+err.Error())
		return
	}
	var m catalog.Model
	var err error
	switch {
	case req.Path != "":
		m, err = catalog.AddFile(s.R.Home, req.Path, req.Vision)
	case req.Repo != "" && req.File != "":
		m, err = s.addRepo(r.Context(), req.Repo, req.File)
	default:
		fail(w, 400, "mande caminho (um GGUF deste PC), ou repo e arquivo (do Hugging Face)")
		return
	}
	if err != nil {
		fail(w, 400, err.Error())
		return
	}
	// carregada com o arquivo antigo: a proxima conversa abre de novo
	s.gen.Lock()
	defer s.gen.Unlock()
	s.unload(m.ID)
	writeJSON(w, map[string]any{"id": m.ID, "nome": m.Label, "visao": m.Sees()})
}

func (s *Server) addRepo(ctx context.Context, repo, file string) (catalog.Model, error) {
	files, vision, err := catalog.HubFiles(ctx, repo, s.Info.RAMGB)
	if err != nil {
		return catalog.Model{}, err
	}
	var size int64
	for _, f := range files {
		if f.Name == file {
			size = f.Size
		}
	}
	return catalog.AddRepo(s.R.Home, repo, file, size, vision.Name, vision.Size)
}

// dropModel tira da lista uma IA que a pessoa trouxe, e apaga o que o
// Open-LLMs baixou dela. O arquivo que ja era da pessoa fica onde esta.
func (s *Server) dropModel(w http.ResponseWriter, r *http.Request) {
	m, ok := catalog.ByID(r.PathValue("id"))
	if !ok || !m.Added {
		fail(w, 404, "essa IA nao esta entre as que voce trouxe")
		return
	}
	s.gen.Lock()
	defer s.gen.Unlock()
	s.unload(m.ID)
	if err := s.R.RemoveModel(m); err != nil {
		fail(w, 500, err.Error())
		return
	}
	writeJSON(w, map[string]any{"ok": true})
}

// unload fecha a IA id, se for ela a carregada. Precisa da vez (s.gen).
func (s *Server) unload(id string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.be != nil && s.active == id {
		s.be.Close()
		s.be, s.active, s.cached, s.loraOn = nil, "", nil, ""
	}
}

func (s *Server) search(w http.ResponseWriter, r *http.Request) {
	q := strings.TrimSpace(r.URL.Query().Get("q"))
	if q == "" {
		fail(w, 400, "falta o que procurar (q)")
		return
	}
	list, err := catalog.SearchHub(r.Context(), q)
	if err != nil {
		fail(w, 502, err.Error())
		return
	}
	writeJSON(w, map[string]any{"data": list})
}

func (s *Server) searchFiles(w http.ResponseWriter, r *http.Request) {
	files, vision, err := catalog.HubFiles(r.Context(), r.URL.Query().Get("repo"), s.Info.RAMGB)
	if err != nil {
		fail(w, 502, err.Error())
		return
	}
	writeJSON(w, map[string]any{"data": files, "visao": vision.Name, "visao_gb": vision.GB})
}
