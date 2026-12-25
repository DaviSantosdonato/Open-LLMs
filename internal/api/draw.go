package api

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"math/rand/v2"
	"net/http"
	"regexp"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/OpenWorld-lab/Open-LLMs/internal/backend"
	"github.com/OpenWorld-lab/Open-LLMs/internal/catalog"
)

const maxDraw = 2000 // letras do pedido

// Drawing e o que desenhar: o pedido em ingles e o tamanho em pixels.
type Drawing struct {
	Prompt        string
	Width, Height int
	Seed          int64
}

// DrawFunc cria a imagem e devolve o PNG, em base64.
type DrawFunc func(ctx context.Context, d Drawing, prog progress) (string, error)

type sdJob struct {
	ID       string
	Status   string
	Progress struct {
		Stage            string
		Completed, Total *int64
	}
	Error  *struct{ Message string }
	Result *struct {
		Images []struct {
			B64 string `json:"b64_json"`
		}
	}
}

func (s *Server) draw(ctx context.Context, d Drawing, prog progress) (string, error) {
	url, done, err := s.keep("desenhar", catalog.Painter.ID, func() (*backend.Helper, error) {
		step := func(label string) func(int64, int64) { return func(d, t int64) { prog(label, d, t) } }
		if err := s.R.InstallSDCtx(ctx, step("Instalando o stable-diffusion.cpp")); err != nil {
			return nil, err
		}
		for _, m := range []catalog.Model{catalog.TinyVAE, catalog.Painter} {
			if err := s.R.InstallModelCtx(ctx, m, step("Baixando "+m.Label)); err != nil {
				return nil, err
			}
		}
		prog("Ligando "+catalog.Painter.Label, 0, 0)
		return backend.StartPainter(s.R, s.R.ModelPath(catalog.Painter), s.R.ModelPath(catalog.TinyVAE))
	})
	if err != nil {
		return "", err
	}
	defer done()
	var j sdJob
	err = ask(ctx, url+"/sdcpp/v1/img_gen", map[string]any{
		"prompt": d.Prompt, "width": d.Width, "height": d.Height, "seed": d.Seed,
		"batch_count": 1, "output_format": "png", "embed_image_metadata": false,
		"sample_params": map[string]any{
			"sample_method": "lcm", "scheduler": "lcm", "sample_steps": 4,
			"guidance": map[string]any{"txt_cfg": 1.0},
		},
	}, &j)
	if err != nil {
		return "", err
	}
	id := j.ID
	for {
		select {
		case <-ctx.Done():
			// a pessoa desistiu: para de gastar o processador
			c, stop := context.WithTimeout(context.Background(), 5*time.Second)
			defer stop()
			ask(c, url+"/sdcpp/v1/jobs/"+id+"/cancel", map[string]any{}, &j)
			return "", ctx.Err()
		case <-time.After(300 * time.Millisecond):
		}
		req, err := http.NewRequestWithContext(ctx, "GET", url+"/sdcpp/v1/jobs/"+id, nil)
		if err != nil {
			return "", err
		}
		j = sdJob{}
		if err := send(req, &j); err != nil {
			return "", err
		}
		switch j.Status {
		case "completed":
			if j.Result == nil || len(j.Result.Images) == 0 || j.Result.Images[0].B64 == "" {
				return "", errors.New("a IA terminou sem devolver a imagem")
			}
			return j.Result.Images[0].B64, nil
		case "failed", "cancelled":
			if j.Error != nil {
				return "", errors.New("a IA de imagens parou: " + j.Error.Message)
			}
			return "", errors.New("a IA de imagens parou")
		}
		if p := j.Progress; p.Stage == "sampling" && p.Completed != nil && p.Total != nil {
			prog("Desenhando", *p.Completed, *p.Total)
		} else {
			prog("Desenhando", 0, 0)
		}
	}
}

// Esta IA nao tem filtro proprio, e o app e usado por gente de toda idade:
// pedidos de nudez e sexo nao passam, nem no texto da pessoa nem no traduzido.
var adult = regexp.MustCompile(`(?i)(^|[^\pL])(nude|nudes|nudity|naked|nsfw|topless|porn\pL*|hentai|erotic\pL*|sex|sexy|sexual\pL*|genitals?|penis|vagina|nipples?|lingerie|fetish\pL*|undressed|bare breasts?|nua|nuas|nu|nus|nudez|pelad[oa]s?|sexo|sexuais|pornô|erótic[oa]s?|pênis|mamilos?|sem roupas?)([^\pL]|$)`)

type drawReq struct {
	Model  string `json:"model"`
	Prompt string `json:"prompt"`
	N      *int   `json:"n"`
	Size   string `json:"size"`
	Format string `json:"response_format"`
	Seed   *int64 `json:"seed"`
	Extra  struct {
		IA       string `json:"ia"`       // quem passa o pedido para o ingles
		Motor    string `json:"motor"`    // "llama.cpp" ou o proprio
		Anterior string `json:"anterior"` // o pedido da imagem anterior da conversa
	} `json:"open_llms"`
}

var sizes = map[string][2]int{"": {512, 512}, "auto": {512, 512}, "512x512": {512, 512}, "768x512": {768, 512}, "512x768": {512, 768}}

func (s *Server) drawing(w http.ResponseWriter, r *http.Request) (req drawReq, d Drawing, ok bool) {
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 1<<20)).Decode(&req); err != nil {
		fail(w, 400, "pedido invalido: "+err.Error())
		return
	}
	req.Prompt = strings.TrimSpace(req.Prompt)
	size, known := sizes[req.Size]
	switch {
	case req.Prompt == "":
		fail(w, 400, "diga o que desenhar, no campo prompt")
	case utf8.RuneCountInString(req.Prompt) > maxDraw:
		fail(w, 400, fmt.Sprintf("o pedido passa de %d letras", maxDraw))
	case !known:
		fail(w, 400, "size precisa ser 512x512, 768x512 ou 512x768")
	case req.N != nil && *req.N != 1:
		fail(w, 400, "por enquanto e uma imagem por pedido (n: 1)")
	case req.Format != "" && req.Format != "b64_json":
		fail(w, 400, "response_format precisa ser b64_json: aqui nao ha endereco para baixar")
	case adult.MatchString(req.Prompt):
		fail(w, 400, errAdult.Error())
	default:
		if m := strings.TrimPrefix(req.Model, "open-llms/"); m != "" && m != catalog.Painter.ID {
			fail(w, 404, fmt.Sprintf("a IA %q nao cria imagens; use %s", m, catalog.Painter.ID))
			return
		}
		d = Drawing{Prompt: req.Prompt, Width: size[0], Height: size[1], Seed: rand.Int64N(1 << 31)}
		if req.Seed != nil {
			d.Seed = *req.Seed
		}
		return req, d, true
	}
	return
}

var errAdult = errors.New("não crio imagens de nudez nem de sexo")

// make passa o pedido para o ingles e desenha.
func (s *Server) make(ctx context.Context, req drawReq, d *Drawing, prog progress) (string, error) {
	t, err := s.english(ctx, req, prog)
	if err != nil {
		return "", err
	}
	if adult.MatchString(t) {
		return "", errAdult
	}
	d.Prompt = t
	return s.Draw(ctx, *d, prog)
}

// english: a IA de imagens so entende bem ingles. Quem traduz e a IA pedida
// ou a que ja estiver ligada; sem nenhuma, vai o texto como veio.
func (s *Server) english(ctx context.Context, req drawReq, prog progress) (string, error) {
	s.mu.Lock()
	id, motor := s.active, s.motor
	s.mu.Unlock()
	if req.Extra.IA != "" {
		id, motor = req.Extra.IA, req.Extra.Motor != "llama.cpp"
	}
	mo, ok := catalog.ByID(id)
	if !ok {
		return req.Prompt, nil
	}
	s.gen.Lock()
	defer s.gen.Unlock()
	be, err := s.ensure(ctx, mo, motor && mo.OwnMotor, false, prog)
	if err != nil {
		return "", err
	}
	if err := s.useLora(mo.ID, be, ""); err != nil {
		return "", err
	}
	prog("Preparando o pedido", 0, 0)
	s.mu.Lock()
	s.cached = nil
	s.mu.Unlock()
	if t, ok := be.(backend.Tuner); ok {
		zero, cold := 0, 0.0
		t.SetParams(backend.Params{MaxTokens: 150, Think: &zero, Temp: &cold})
		defer t.SetParams(backend.Params{})
	}
	q := "Rewrite the request below as a prompt for an image generator. Answer in English, with one line of at most 40 words: the subject first, then the details, the setting, and the style. Keep everything the person asked for and do not add new subjects. Answer only with the prompt."
	if a := strings.TrimSpace(req.Extra.Anterior); a != "" && utf8.RuneCountInString(a) <= maxDraw {
		q += "\n\nThe previous image was: " + a + "\nIf the request only changes that image, write the whole prompt again with the change. If it asks for something else, ignore the previous image."
	}
	be.Reset()
	defer be.Reset()
	var out strings.Builder
	_, err = be.Send(ctx, []backend.Msg{{Role: "user", Content: q + "\n\nRequest: " + req.Prompt}}, func(t string, thinking bool) {
		if !thinking {
			out.WriteString(t)
		}
	})
	if err != nil {
		return "", err
	}
	t := strings.TrimSpace(out.String())
	if i := strings.LastIndex(t, "</think>"); i >= 0 {
		t = strings.TrimSpace(t[i+len("</think>"):])
	}
	t, _, _ = strings.Cut(t, "\n")
	t = strings.Trim(strings.TrimSpace(strings.TrimPrefix(t, "Prompt:")), "\"“”*` ")
	if n := utf8.RuneCountInString(t); n < 3 || n > maxDraw {
		return req.Prompt, nil
	}
	return t, nil
}

// images segue a rota da OpenAI.
func (s *Server) images(w http.ResponseWriter, r *http.Request) {
	req, d, ok := s.drawing(w, r)
	if !ok {
		return
	}
	img, err := s.make(r.Context(), req, &d, quiet)
	switch {
	case errors.Is(err, errAdult):
		fail(w, 400, err.Error())
	case err != nil:
		if r.Context().Err() == nil {
			fail(w, 500, err.Error())
		}
	default:
		writeJSON(w, map[string]any{"created": time.Now().Unix(), "data": []any{map[string]any{"b64_json": img, "revised_prompt": d.Prompt}}})
	}
}

// drawLines (POST /v1/desenhar) e o mesmo, com o andamento em linhas de JSON.
func (s *Server) drawLines(w http.ResponseWriter, r *http.Request) {
	req, d, ok := s.drawing(w, r)
	if !ok {
		return
	}
	line := func(v any) {
		json.NewEncoder(w).Encode(v)
		if f, ok := w.(http.Flusher); ok {
			f.Flush()
		}
	}
	w.Header().Set("Content-Type", "application/x-ndjson")
	last, was := time.Time{}, ""
	img, err := s.make(r.Context(), req, &d, func(label string, done, total int64) {
		if label != was || time.Since(last) > 200*time.Millisecond {
			last, was = time.Now(), label
			line(map[string]any{"status": label, "feito": done, "total": total})
		}
	})
	if err != nil {
		line(map[string]any{"erro": err.Error()})
		return
	}
	line(map[string]any{"imagem": img, "pedido": d.Prompt})
}
