package api

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"math/rand"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
	"time"

	"github.com/OpenWorld-lab/Open-LLMs/internal/backend"
	"github.com/OpenWorld-lab/Open-LLMs/internal/catalog"
	"github.com/OpenWorld-lab/Open-LLMs/model"
)

// ---------- /v1/treino: treinar uma IA local (LoRA) ----------

type pair struct {
	Pergunta string `json:"pergunta"`
	Resposta string `json:"resposta"`
}

type trainReq struct {
	Model     string  `json:"model"`
	Nome      string  `json:"nome"`
	Exemplos  []pair  `json:"exemplos"`
	Prova     []pair  `json:"prova"`      // exemplos so para medir (a IA nao aprende com eles)
	Rodadas   int     `json:"rodadas"`    // quantas vezes passa por todos os exemplos
	Taxa      float64 `json:"taxa"`       // tamanho de cada passo
	Posto     int     `json:"posto"`      // tamanho das pecinhas
	Camadas   int     `json:"camadas"`    // quantas camadas do fim aprendem
	Lote      int     `json:"lote"`       // exemplos por passo
	MaxTokens int     `json:"max_tokens"` // corte de cada exemplo
	Continuar bool    `json:"continuar"`  // continua um LoRA ja salvo com esse nome
}

// TrainState e o andamento do treino (GET /v1/treino).
type TrainState struct {
	Nome     string    `json:"nome"`
	Modelo   string    `json:"modelo"`
	Estado   string    `json:"estado"` // preparando, treinando, pronto, parado, erro
	Passo    int       `json:"passo"`
	Total    int       `json:"total"`
	Rodada   int       `json:"rodada"`
	Perdas   []float32 `json:"perdas"` // erro medio de cada passo
	Prova    []float32 `json:"prova"`  // erro na prova, antes e depois de cada rodada
	Exemplos int       `json:"exemplos"`
	Cortados int       `json:"cortados"`   // exemplos que nao couberam
	Restante int       `json:"restante_s"` // segundos que faltam (estimativa)
	Erro     string    `json:"erro,omitempty"`
	Inicio   time.Time `json:"inicio"`
	Arquivo  string    `json:"arquivo,omitempty"`
	cancel   context.CancelFunc
	tr       *model.Trainer
}

// LoraInfo descreve um LoRA salvo.
type LoraInfo struct {
	Nome     string    `json:"nome"`
	Modelo   string    `json:"modelo"`
	Exemplos int       `json:"exemplos"`
	Rodadas  int       `json:"rodadas"`
	Perda    float32   `json:"perda"`
	Prova    []float32 `json:"prova,omitempty"`
	Data     time.Time `json:"data"`
}

// learned e o erro medio de uma rodada em que nao ha mais o que aprender.
const learned = 0.1

var nameRe = regexp.MustCompile(`[^a-z0-9_-]+`)

// LoraName limpa um nome para virar arquivo.
func LoraName(s string) string {
	s = nameRe.ReplaceAllString(strings.ToLower(strings.TrimSpace(s)), "-")
	s = strings.Trim(s, "-")
	if len(s) > 40 {
		s = s[:40]
	}
	return s
}

func (s *Server) loraDir(modelID string) string { return filepath.Join(s.R.Home, "lora", modelID) }

func (s *Server) loraPath(modelID, name string) string {
	return filepath.Join(s.loraDir(modelID), name+".lora")
}

// loraFor acha o LoRA salvo (ou em treino) com esse nome.
func (s *Server) loraFor(modelID, name string) (*model.Lora, error) {
	s.mu.Lock()
	if j := s.train; j != nil && j.tr != nil && j.Modelo == modelID && j.Nome == name {
		l := j.tr.L
		s.mu.Unlock()
		return l, nil
	}
	p := s.loraPath(modelID, name)
	if l := s.loraCache[p]; l != nil {
		s.mu.Unlock()
		return l, nil
	}
	s.mu.Unlock()
	l, err := model.LoadLora(p)
	if err != nil {
		if errors.Is(err, os.ErrNotExist) {
			return nil, fmt.Errorf("o treino %q nao existe para esta IA", name)
		}
		return nil, err
	}
	s.mu.Lock()
	if s.loraCache == nil {
		s.loraCache = map[string]*model.Lora{}
	}
	s.loraCache[p] = l
	s.mu.Unlock()
	return l, nil
}

// useLora deixa ligado na IA carregada o LoRA pedido (ou nenhum).
func (s *Server) useLora(modelID string, be backend.Backend, name string) error {
	s.mu.Lock()
	on := s.loraOn
	s.mu.Unlock()
	if on == name {
		return nil
	}
	lb, ok := be.(backend.Learner)
	if !ok {
		if name == "" {
			return nil
		}
		return errors.New("IAs treinadas so rodam no motor do Open-LLMs")
	}
	var l *model.Lora
	if name != "" {
		var err error
		if l, err = s.loraFor(modelID, name); err != nil {
			return err
		}
	}
	if err := lb.SetLora(l); err != nil {
		return err
	}
	s.mu.Lock()
	s.loraOn, s.cached = name, nil
	s.mu.Unlock()
	return nil
}

func (s *Server) trainState(w http.ResponseWriter, r *http.Request) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.train == nil {
		writeJSON(w, map[string]any{"estado": ""})
		return
	}
	writeJSON(w, s.train)
}

func (s *Server) stopTrain(w http.ResponseWriter, r *http.Request) {
	s.mu.Lock()
	j := s.train
	s.mu.Unlock()
	if j != nil && j.cancel != nil {
		j.cancel()
	}
	writeJSON(w, map[string]any{"ok": true})
}

func (s *Server) startTrain(w http.ResponseWriter, r *http.Request) {
	var req trainReq
	if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
		fail(w, 400, "pedido invalido: "+err.Error())
		return
	}
	mo, ok := catalog.ByID(strings.TrimPrefix(req.Model, "open-llms/"))
	if !ok {
		fail(w, 404, fmt.Sprintf("a IA %q nao existe no catalogo do Open-LLMs", req.Model))
		return
	}
	if !mo.OwnMotor || !s.R.HasModel(mo) {
		fail(w, 400, "o treino so funciona em IAs baixadas que rodam no motor do Open-LLMs")
		return
	}
	name := LoraName(req.Nome)
	if name == "" {
		fail(w, 400, "de um nome para o treino")
		return
	}
	var ex []pair
	for _, p := range req.Exemplos {
		if strings.TrimSpace(p.Pergunta) != "" && strings.TrimSpace(p.Resposta) != "" {
			ex = append(ex, p)
		}
	}
	if len(ex) == 0 {
		fail(w, 400, "mande pelo menos um exemplo de pergunta e resposta")
		return
	}
	if len(ex) > 2000 {
		fail(w, 400, "no maximo 2000 exemplos por treino")
		return
	}
	req.Rodadas = clampInt(req.Rodadas, 2, 1, 20)
	req.Posto = clampInt(req.Posto, 8, 1, 64)
	req.Lote = clampInt(req.Lote, 4, 1, 32)
	req.MaxTokens = clampInt(req.MaxTokens, 384, 64, 1024)
	if req.Taxa <= 0 || req.Taxa > 1e-2 {
		req.Taxa = 2e-4
	}
	s.mu.Lock()
	if s.train != nil && (s.train.Estado == "preparando" || s.train.Estado == "treinando") {
		s.mu.Unlock()
		fail(w, 409, "ja tem um treino rodando: pare ele antes")
		return
	}
	ctx, cancel := context.WithCancel(context.Background())
	j := &TrainState{Nome: name, Modelo: mo.ID, Estado: "preparando", Inicio: time.Now(), cancel: cancel,
		Perdas: []float32{}, Prova: []float32{}}
	s.train = j
	s.mu.Unlock()
	go s.runTrain(ctx, j, mo, req, ex)
	s.mu.Lock()
	defer s.mu.Unlock()
	writeJSON(w, j)
}

// general sao perguntas comuns, de assuntos variados. A propria IA responde
// antes do treino, e as respostas entram junto com os exemplos: sem isso ela
// aprende o novo e esquece o que sabia.
var general = []string{
	"Qual a capital da Argentina?", "Quanto é 7 vezes 6?", "Quem foi Santos Dumont?",
	"O que é a fotossíntese?", "Em que continente fica o Egito?", "Quem escreveu Dom Casmurro?",
	"Qual é o maior planeta do Sistema Solar?", "O que faz o coração?", "Que horas são quando é meio-dia?",
	"Quem é o autor de Romeu e Julieta?", "O que se vende numa padaria?", "Qual a língua falada no México?",
	"Em que ano o homem pisou na Lua?", "Para que serve um termômetro?", "Qual a cor do céu num dia limpo?",
	"What is the capital of Italy?",
}

// known pergunta a IA, ainda sem o treino, as n primeiras de general.
func (s *Server) known(ctx context.Context, be backend.Backend, n int) []pair {
	if t, ok := be.(backend.Tuner); ok {
		zero, cold := 0, 0.0
		t.SetParams(backend.Params{MaxTokens: 60, Think: &zero, Temp: &cold})
		defer t.SetParams(backend.Params{})
	}
	defer be.Reset()
	var out []pair
	for _, q := range general[:n] {
		if ctx.Err() != nil {
			break
		}
		be.Reset()
		q += " Responda em uma frase curta."
		var a strings.Builder
		_, err := be.Send(ctx, []backend.Msg{{Role: "user", Content: q}}, func(t string, thinking bool) {
			if !thinking {
				a.WriteString(t)
			}
		})
		// resposta cortada no meio ensinaria a parar no meio
		t := strings.TrimSpace(a.String())
		if err == nil && t != "" && strings.ContainsAny(t[len(t)-1:], ".!?") {
			out = append(out, pair{Pergunta: q, Resposta: t})
		}
	}
	return out
}

func clampInt(v, def, lo, hi int) int {
	if v == 0 {
		return def
	}
	return min(max(v, lo), hi)
}

func (s *Server) runTrain(ctx context.Context, j *TrainState, mo catalog.Model, req trainReq, ex []pair) {
	set := func(f func()) { s.mu.Lock(); f(); s.mu.Unlock() }
	failJob := func(err error) {
		set(func() {
			j.Estado, j.Erro = "erro", err.Error()
			if ctx.Err() != nil {
				j.Estado, j.Erro = "parado", ""
			}
			j.tr = nil
			s.status = ""
		})
	}
	s.gen.Lock()
	be, err := s.ensure(ctx, mo, true, false, func(string, int64, int64) {})
	if err != nil {
		s.gen.Unlock()
		failJob(err)
		return
	}
	lb, ok := be.(backend.Learner)
	var dec *model.Decoder
	if ok {
		dec, err = lb.Decoder()
	} else {
		err = errors.New("esta IA nao pode ser treinada")
	}
	if err != nil {
		s.gen.Unlock()
		failJob(err)
		return
	}
	var l *model.Lora
	path := s.loraPath(mo.ID, j.Nome)
	if req.Continuar {
		l, _ = model.LoadLora(path)
	}
	if l == nil {
		layers := req.Camadas
		if layers <= 0 {
			layers = max(4, dec.Layers()/4)
		}
		l, err = model.NewLora(dec, req.Posto, float32(2*req.Posto), layers, time.Now().UnixNano())
	}
	var tr *model.Trainer
	if err == nil {
		tr, err = model.NewTrainer(dec, l, float32(req.Taxa))
	}
	if err == nil {
		// o treino mexe na IA: a conversa do cache e as respostas usam o LoRA novo
		// so quando pedirem por ele
		err = lb.SetLora(nil)
	}
	s.mu.Lock()
	s.loraOn, s.cached = "", nil
	s.mu.Unlock()
	if err != nil {
		s.gen.Unlock()
		failJob(err)
		return
	}
	set(func() { s.status = "Anotando o que a IA já sabe" })
	kept := s.known(ctx, be, min(max(len(ex), 4), len(general)))
	set(func() { j.tr = tr; s.status = "Treinando " + j.Nome })
	build := func(ps []pair) ([]*model.Example, int) {
		var out []*model.Example
		cut := 0
		for _, p := range ps {
			e, ok := lb.Example(p.Pergunta, p.Resposta, req.MaxTokens)
			if !ok {
				cut++
				continue
			}
			out = append(out, &e)
		}
		return out, cut
	}
	train, cut := build(ex)
	taught := len(train)
	if taught > 0 {
		more, _ := build(kept)
		train = append(train, more...)
	}
	test, _ := build(req.Prova)
	s.gen.Unlock()
	if len(train) == 0 {
		failJob(errors.New("nenhum exemplo coube: as perguntas estao longas demais"))
		return
	}
	steps := req.Rodadas * ((len(train) + req.Lote - 1) / req.Lote)
	set(func() { j.Exemplos, j.Cortados, j.Total = taught, cut, steps })

	// as camadas de baixo nao mudam: roda uma vez so por exemplo
	for i, e := range append(append([]*model.Example(nil), train...), test...) {
		if ctx.Err() != nil {
			failJob(ctx.Err())
			return
		}
		s.gen.Lock()
		err := tr.Prepare(e)
		s.gen.Unlock()
		if err != nil {
			failJob(err)
			return
		}
		set(func() { s.status = fmt.Sprintf("Preparando os exemplos (%d de %d)", i+1, len(train)+len(test)) })
	}
	exam := func() float32 {
		if len(test) == 0 {
			return 0
		}
		var sum float32
		for _, e := range test {
			s.gen.Lock()
			l, _ := tr.Loss(*e)
			s.gen.Unlock()
			sum += l
		}
		return sum / float32(len(test))
	}
	if len(test) > 0 {
		v := exam()
		set(func() { j.Prova = append(j.Prova, v) })
	}
	set(func() { j.Estado = "treinando" })
	rng := rand.New(rand.NewSource(time.Now().UnixNano()))
	done := 0
	tStart := time.Now()
	save := func() error {
		if err := os.MkdirAll(s.loraDir(mo.ID), 0o755); err != nil {
			return err
		}
		if err := l.Save(path); err != nil {
			return err
		}
		s.mu.Lock()
		info := LoraInfo{Nome: j.Nome, Modelo: mo.ID, Exemplos: taught, Rodadas: j.Rodada, Prova: j.Prova, Data: time.Now()}
		if n := len(j.Perdas); n > 0 {
			info.Perda = j.Perdas[n-1]
		}
		if s.loraCache == nil {
			s.loraCache = map[string]*model.Lora{}
		}
		s.loraCache[path] = l
		s.mu.Unlock()
		b, _ := json.MarshalIndent(info, "", "  ")
		return os.WriteFile(strings.TrimSuffix(path, ".lora")+".json", b, 0o644)
	}
	for ep := 0; ep < req.Rodadas; ep++ {
		order, sum := rng.Perm(len(train)), 0.0
		for b0 := 0; b0 < len(order); b0 += req.Lote {
			if ctx.Err() != nil {
				save()
				failJob(ctx.Err())
				return
			}
			var batch []model.Example
			for _, i := range order[b0:min(b0+req.Lote, len(order))] {
				batch = append(batch, *train[i])
			}
			s.gen.Lock()
			loss, err := tr.Step(batch)
			s.gen.Unlock()
			if err != nil {
				failJob(err)
				return
			}
			done++
			sum += float64(loss) * float64(len(batch))
			left := int(time.Since(tStart).Seconds() / float64(done) * float64(steps-done))
			set(func() {
				j.Passo, j.Rodada, j.Restante = done, ep+1, left
				j.Perdas = append(j.Perdas, float32(int(loss*1000))/1000)
				s.status = fmt.Sprintf("Treinando %s (passo %d de %d)", j.Nome, done, steps)
			})
		}
		if len(test) > 0 {
			v := exam()
			set(func() { j.Prova = append(j.Prova, float32(int(v*1000))/1000) })
		}
		if err := save(); err != nil {
			failJob(err)
			return
		}
		// ja sabe os exemplos de cor: seguir so faz ela esquecer o resto (num
		// teste, passou a dizer que a capital do Brasil e Paris)
		if sum/float64(len(train)) < learned {
			break
		}
	}
	set(func() {
		j.Estado, j.Restante, j.Arquivo, j.tr = "pronto", 0, path, nil
		s.status = ""
	})
}

// loras lista os treinos salvos (GET /v1/lora).
func (s *Server) loras(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, map[string]any{"data": s.savedLoras()})
}

func (s *Server) savedLoras() []LoraInfo {
	var out []LoraInfo
	files, _ := filepath.Glob(filepath.Join(s.R.Home, "lora", "*", "*.json"))
	for _, f := range files {
		var li LoraInfo
		b, err := os.ReadFile(f)
		if err != nil || json.Unmarshal(b, &li) != nil {
			continue
		}
		if _, err := os.Stat(strings.TrimSuffix(f, ".json") + ".lora"); err != nil {
			continue
		}
		out = append(out, li)
	}
	sort.Slice(out, func(a, b int) bool { return out[a].Data.After(out[b].Data) })
	return out
}

// dropLora apaga um treino salvo (DELETE /v1/lora?model=...&nome=...).
func (s *Server) dropLora(w http.ResponseWriter, r *http.Request) {
	mid, name := r.URL.Query().Get("model"), LoraName(r.URL.Query().Get("nome"))
	if _, ok := catalog.ByID(mid); !ok || name == "" {
		fail(w, 400, "diga a IA e o nome do treino")
		return
	}
	s.mu.Lock()
	if j := s.train; j != nil && j.tr != nil && j.Modelo == mid && j.Nome == name {
		s.mu.Unlock()
		fail(w, 409, "esse treino esta rodando: pare ele antes")
		return
	}
	p := s.loraPath(mid, name)
	delete(s.loraCache, p)
	if s.active == mid && s.loraOn == name {
		s.loraOn = "-" // forca religar sem ele na proxima resposta
	}
	s.mu.Unlock()
	os.Remove(p)
	os.Remove(strings.TrimSuffix(p, ".lora") + ".json")
	writeJSON(w, map[string]any{"ok": true})
}
