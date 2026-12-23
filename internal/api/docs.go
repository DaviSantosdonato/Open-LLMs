package api

import (
	"context"
	"encoding/base64"
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"io/fs"
	"math"
	"net/http"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"time"
	"unicode/utf8"

	"github.com/OpenWorld-lab/Open-LLMs/internal/backend"
	"github.com/OpenWorld-lab/Open-LLMs/internal/catalog"
	"github.com/OpenWorld-lab/Open-LLMs/internal/docs"
)

// EmbedFunc transforma textos em vetores. O sentido parecido fica perto.
type EmbedFunc func(ctx context.Context, texts []string, prog progress) ([][]float32, error)

const (
	embedBatch = 16
	embedCtx   = 2048 // o maximo desta IA
	maxHits    = 4    // trechos por resposta: mais que isso demora para ler na CPU
	maxFolder  = 500  // arquivos de uma pasta so
)

func (s *Server) embed(ctx context.Context, texts []string, prog progress) ([][]float32, error) {
	url, done, err := s.helper(ctx, "busca", catalog.Embedder, prog, "--embeddings",
		"-c", fmt.Sprint(embedCtx), "-b", fmt.Sprint(embedCtx), "-ub", fmt.Sprint(embedCtx), "-np", "1")
	if err != nil {
		return nil, err
	}
	defer done()
	var out [][]float32
	for b := range slices.Chunk(texts, embedBatch) {
		var r struct {
			Data []struct {
				Index     int
				Embedding []float32
			}
		}
		if err := ask(ctx, url+"/v1/embeddings", map[string]any{"input": b}, &r); err != nil {
			return nil, err
		}
		if len(r.Data) != len(b) {
			return nil, errors.New("a IA de busca devolveu menos vetores que textos")
		}
		part := make([][]float32, len(b))
		for _, d := range r.Data {
			if d.Index < 0 || d.Index >= len(part) {
				return nil, errors.New("a IA de busca respondeu fora do formato")
			}
			part[d.Index] = d.Embedding
		}
		out = append(out, part...)
	}
	return out, nil
}

// ---------- /v1/embeddings ----------

func (s *Server) embeddings(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Model  string          `json:"model"`
		Input  json.RawMessage `json:"input"`
		Format string          `json:"encoding_format"`
	}
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 16<<20)).Decode(&req); err != nil {
		fail(w, 400, "pedido invalido: "+err.Error())
		return
	}
	if m := strings.TrimPrefix(req.Model, "open-llms/"); m != "" && m != catalog.Embedder.ID {
		fail(w, 404, fmt.Sprintf("a IA %q nao faz embeddings; use %s", req.Model, catalog.Embedder.ID))
		return
	}
	var texts []string
	var one string
	if json.Unmarshal(req.Input, &one) == nil {
		texts = []string{one}
	} else if json.Unmarshal(req.Input, &texts) != nil {
		fail(w, 400, "input precisa ser um texto ou uma lista de textos")
		return
	}
	if len(texts) == 0 || len(texts) > 2048 {
		fail(w, 400, "input precisa ter de 1 a 2048 textos")
		return
	}
	chars := 0
	for i, t := range texts {
		if strings.TrimSpace(t) == "" {
			fail(w, 400, fmt.Sprintf("o texto %d esta vazio", i+1))
			return
		}
		chars += utf8.RuneCountInString(t)
	}
	if req.Format != "" && req.Format != "float" && req.Format != "base64" {
		fail(w, 400, "encoding_format precisa ser float ou base64")
		return
	}
	vecs, err := s.Embed(r.Context(), texts, quiet)
	if err != nil {
		if r.Context().Err() == nil {
			fail(w, 500, err.Error())
		}
		return
	}
	data := make([]any, len(vecs))
	for i, v := range vecs {
		var e any = v
		if req.Format == "base64" {
			b := make([]byte, 0, 4*len(v))
			for _, x := range v {
				b = binary.LittleEndian.AppendUint32(b, math.Float32bits(x))
			}
			e = base64.StdEncoding.EncodeToString(b)
		}
		data[i] = map[string]any{"object": "embedding", "index": i, "embedding": e}
	}
	writeJSON(w, map[string]any{"object": "list", "model": catalog.Embedder.ID, "data": data,
		"usage": map[string]int{"prompt_tokens": chars / 4, "total_tokens": chars / 4}}) // estimado
}

// ---------- /v1/documentos ----------

// library e a biblioteca de documentos: o que ja foi lido e o que esta sendo.
type library struct {
	mu     sync.Mutex
	docs   []docs.Doc
	loaded bool
	queue  []string
	busy   bool
	cancel context.CancelFunc
	now    docState
	errs   []docError
}

type docState struct {
	Nome   string `json:"nome"`
	Fase   string `json:"fase"`
	Feito  int64  `json:"feito"`
	Total  int64  `json:"total"`
	Faltam int    `json:"faltam"` // arquivos na fila, fora este
}

type docError struct {
	Nome string `json:"nome"`
	Erro string `json:"erro"`
}

func (l *library) stop() {
	l.mu.Lock()
	defer l.mu.Unlock()
	l.queue = nil
	if l.cancel != nil {
		l.cancel()
	}
}

// all devolve os documentos, lendo do disco so na primeira vez.
func (s *Server) allDocs() []docs.Doc {
	s.lib.mu.Lock()
	defer s.lib.mu.Unlock()
	if !s.lib.loaded {
		s.lib.docs, s.lib.loaded = docs.Load(s.R.Home), true
	}
	return slices.Clone(s.lib.docs)
}

func (s *Server) listDocs(w http.ResponseWriter, r *http.Request) {
	data := []any{}
	for _, d := range s.allDocs() {
		changed, gone := d.Stale()
		data = append(data, map[string]any{"id": d.ID, "nome": d.Name, "caminho": d.Path,
			"trechos": len(d.Chunks), "mudou": changed, "sumiu": gone})
	}
	s.lib.mu.Lock()
	defer s.lib.mu.Unlock()
	res := map[string]any{"object": "list", "data": data, "erros": append([]docError{}, s.lib.errs...)}
	if s.lib.busy {
		st := s.lib.now
		st.Faltam = len(s.lib.queue)
		res["lendo"] = st
	}
	writeJSON(w, res)
}

// addDocs poe um arquivo (ou os de uma pasta) na fila de leitura e responde
// na hora: o andamento aparece em GET /v1/documentos.
func (s *Server) addDocs(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Caminho string `json:"caminho"`
	}
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 1<<20)).Decode(&req); err != nil {
		fail(w, 400, "pedido invalido: "+err.Error())
		return
	}
	p := req.Caminho
	if !filepath.IsAbs(p) {
		fail(w, 400, "mande o caminho completo do arquivo ou da pasta")
		return
	}
	p = filepath.Clean(p)
	st, err := os.Stat(p)
	if err != nil {
		fail(w, 404, "nao achei "+p)
		return
	}
	files := []string{p}
	if st.IsDir() {
		files = folder(p)
		if len(files) == 0 {
			fail(w, 400, "esta pasta nao tem documentos que eu saiba ler")
			return
		}
		if len(files) > maxFolder {
			fail(w, 400, fmt.Sprintf("esta pasta tem mais de %d documentos: escolha uma menor", maxFolder))
			return
		}
	} else if !docs.Knows(p) {
		_, err := docs.Read(p)
		fail(w, 400, err.Error())
		return
	}
	s.lib.mu.Lock()
	defer s.lib.mu.Unlock()
	if !s.lib.busy {
		s.lib.errs = nil
	}
	n := 0
	for _, f := range files {
		if !slices.Contains(s.lib.queue, f) {
			s.lib.queue = append(s.lib.queue, f)
			n++
		}
	}
	if !s.lib.busy {
		ctx, cancel := context.WithCancel(context.Background())
		s.lib.busy, s.lib.cancel = true, cancel
		s.lib.now = docState{Nome: filepath.Base(files[0]), Fase: "Lendo"}
		go s.readDocs(ctx, cancel)
	}
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(202)
	json.NewEncoder(w).Encode(map[string]any{"na_fila": n})
}

// folder lista os documentos de uma pasta e das de dentro, fora as escondidas
// e as de programas.
func folder(root string) []string {
	var out []string
	filepath.WalkDir(root, func(p string, d fs.DirEntry, err error) error {
		if err != nil {
			return nil
		}
		n := d.Name()
		if d.IsDir() {
			if p != root && (strings.HasPrefix(n, ".") || n == "node_modules" || n == "target" || n == "__pycache__") {
				return filepath.SkipDir
			}
			return nil
		}
		// "~$" sao os arquivos que o Word deixa enquanto o documento esta aberto
		if d.Type().IsRegular() && docs.Knows(n) && !strings.HasPrefix(n, ".") && !strings.HasPrefix(n, "~$") {
			out = append(out, p)
		}
		if len(out) > maxFolder {
			return filepath.SkipAll
		}
		return nil
	})
	return out
}

func (s *Server) readDocs(ctx context.Context, cancel context.CancelFunc) {
	defer cancel()
	for {
		s.lib.mu.Lock()
		if len(s.lib.queue) == 0 {
			s.lib.busy, s.lib.cancel = false, nil
			s.lib.mu.Unlock()
			return
		}
		p := s.lib.queue[0]
		s.lib.queue = s.lib.queue[1:]
		s.lib.now = docState{Nome: filepath.Base(p), Fase: "Lendo"}
		s.lib.mu.Unlock()
		if err := s.readDoc(ctx, p); err != nil && ctx.Err() == nil {
			s.lib.mu.Lock()
			s.lib.errs = append(s.lib.errs, docError{filepath.Base(p), err.Error()})
			s.lib.mu.Unlock()
		}
	}
}

func (s *Server) readDoc(ctx context.Context, p string) error {
	st, err := os.Stat(p)
	if err != nil {
		return errors.New("o arquivo sumiu")
	}
	for _, d := range s.allDocs() {
		if changed, _ := d.Stale(); d.Path == p && !changed && d.Model == catalog.Embedder.ID {
			return nil // ja lido, e nao mudou
		}
	}
	pages, err := docs.Read(p)
	if err != nil {
		return err
	}
	d := docs.Doc{ID: docs.ID(p), Name: filepath.Base(p), Path: p, Model: catalog.Embedder.ID,
		Size: st.Size(), Mod: st.ModTime(), Added: time.Now(), Chunks: docs.Split(pages)}
	state := func(fase string, done, total int64) {
		s.lib.mu.Lock()
		s.lib.now.Fase, s.lib.now.Feito, s.lib.now.Total = fase, done, total
		s.lib.mu.Unlock()
	}
	n := int64(len(d.Chunks))
	for i := 0; i < len(d.Chunks); i += embedBatch {
		part := d.Chunks[i:min(i+embedBatch, len(d.Chunks))]
		texts := make([]string, len(part))
		for k, c := range part {
			// o formato em que esta IA foi treinada para guardar documentos
			texts[k] = "title: " + d.Name + " | text: " + c.Text
		}
		state("Entendendo o texto", int64(i), n)
		vecs, err := s.Embed(ctx, texts, state)
		if err != nil {
			return err
		}
		for k := range part {
			part[k].Vec = vecs[k]
		}
	}
	if err := docs.Save(s.R.Home, d); err != nil {
		return err
	}
	s.allDocs() // le os do disco antes, se ainda nao leu
	s.lib.mu.Lock()
	defer s.lib.mu.Unlock()
	s.lib.docs = append([]docs.Doc{d}, slices.DeleteFunc(slices.Clone(s.lib.docs), func(o docs.Doc) bool { return o.ID == d.ID })...)
	return nil
}

func (s *Server) dropDoc(w http.ResponseWriter, r *http.Request) {
	id := r.PathValue("id")
	s.allDocs()
	if err := docs.Delete(s.R.Home, id); err != nil {
		fail(w, 404, "esse documento nao esta na biblioteca")
		return
	}
	s.lib.mu.Lock()
	s.lib.docs = slices.DeleteFunc(slices.Clone(s.lib.docs), func(o docs.Doc) bool { return o.ID == id })
	s.lib.mu.Unlock()
	writeJSON(w, map[string]any{"id": id, "deleted": true})
}

// find acha os trechos dos documentos escolhidos que respondem a pergunta.
func (s *Server) find(ctx context.Context, q string, ids []string, n int, prog progress) ([]docs.Hit, error) {
	all := s.allDocs()
	if !slices.Contains(ids, "*") {
		all = slices.DeleteFunc(all, func(d docs.Doc) bool { return !slices.Contains(ids, d.ID) })
	}
	if len(all) == 0 {
		return nil, errors.New("nenhum desses documentos esta na biblioteca")
	}
	if r := []rune(q); len(r) > 2000 {
		q = string(r[:2000])
	}
	v, err := s.Embed(ctx, []string{"task: search result | query: " + q}, prog)
	if err != nil {
		return nil, err
	}
	return docs.Search(all, q, v[0], n), nil
}

func (s *Server) searchDocs(w http.ResponseWriter, r *http.Request) {
	q := strings.TrimSpace(r.URL.Query().Get("q"))
	if q == "" {
		fail(w, 400, "falta a pergunta (q)")
		return
	}
	hits, err := s.find(r.Context(), q, []string{"*"}, 10, quiet)
	if err != nil {
		fail(w, 400, err.Error())
		return
	}
	writeJSON(w, map[string]any{"object": "list", "data": append([]docs.Hit{}, hits...)})
}

// addSources troca a ultima pergunta por ela mais os trechos que a respondem.
func (s *Server) addSources(ctx context.Context, hist []backend.Msg, ids []string, o *out) error {
	last := &hist[len(hist)-1]
	if last.Role != "user" || strings.TrimSpace(last.Content) == "" {
		return nil
	}
	o.status("Procurando nos documentos", 0, 0)
	q := last.Content
	if utf8.RuneCountInString(q) < 40 {
		// "e quanto custa?" so faz sentido junto da pergunta de antes
		for i := len(hist) - 2; i >= 0; i-- {
			if hist[i].Role == "user" {
				q = hist[i].Content + "\n" + q
				break
			}
		}
	}
	hits, err := s.find(ctx, q, ids, maxHits, o.status)
	if err != nil {
		return err
	}
	o.source = hits
	if len(last.Parts) > 0 {
		last.Parts = append([]backend.Part{{Text: docs.Prompt(hits, "")}}, last.Parts...)
	}
	last.Content = docs.Prompt(hits, last.Content)
	return nil
}
