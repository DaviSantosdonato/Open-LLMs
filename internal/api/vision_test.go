package api

import (
	"bytes"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"image"
	"image/color"
	"image/png"
	"net/http"
	"strings"
	"testing"

	"github.com/OpenWorld-lab/Open-LLMs/internal/memory"
)

func dataURL(c color.Color) string {
	m := image.NewRGBA(image.Rect(0, 0, 16, 16))
	for i := range 256 {
		m.Set(i%16, i/16, c)
	}
	var b bytes.Buffer
	png.Encode(&b, m)
	return "data:image/png;base64," + base64.StdEncoding.EncodeToString(b.Bytes())
}

func img(url string) string { return fmt.Sprintf(`{"type":"image_url","image_url":{"url":%q}}`, url) }

func TestImagemPelaAPI(t *testing.T) {
	tt := newTester(t)
	red, blue := dataURL(color.RGBA{255, 0, 0, 255}), dataURL(color.RGBA{0, 0, 255, 255})
	ask := func(model, msgs string) (int, string) {
		return tt.post(t, `{"model":"`+model+`","messages":[`+msgs+`]}`)
	}

	// texto usa o motor proprio; com imagem, troca para o llama.cpp com a visao
	ask("gemma4-e2b", `{"role":"user","content":"oi"}`)
	first := `{"role":"system","content":"S"},{"role":"user","content":[{"type":"text","text":"antes"},` + img(red) + `,{"type":"text","text":"depois"}]}`
	if code, body := ask("gemma4-e2b", first); code != 200 || !strings.Contains(body, "Olá") {
		t.Fatalf("imagem: %d %s", code, body)
	}
	if got := strings.Join(tt.opens, " "); got != "gemma4-e2b/motor gemma4-e2b/llama+visao" {
		t.Errorf("abriu %s", got)
	}
	h := tt.got[len(tt.got)-1]
	b, _ := json.Marshal(h[1])
	var sent struct {
		Role    string
		Content []struct {
			Type, Text string
			Image      struct{ URL string } `json:"image_url"`
		}
	}
	if err := json.Unmarshal(b, &sent); err != nil || h[0].Role != "system" || len(sent.Content) != 3 ||
		sent.Content[0].Text != "antes" || !strings.HasPrefix(sent.Content[1].Image.URL, "data:image/png;base64,") || sent.Content[2].Text != "depois" {
		t.Fatalf("foi para o llama.cpp: %s", b)
	}

	// a mesma conversa continua; com outra imagem no lugar, e outra conversa
	next := `,{"role":"assistant","content":"Olá, tudo bem?"},{"role":"user","content":"e agora?"}`
	n := tt.resets
	ask("gemma4-e2b", first+next)
	if tt.resets != n || len(tt.opens) != 2 {
		t.Errorf("a continuacao recomecou")
	}
	ask("gemma4-e2b", strings.Replace(first, red, blue, 1)+next)
	if tt.resets != n+1 {
		t.Errorf("trocou a imagem e usou a conversa antiga")
	}

	// mensagens seguidas do usuario viram uma, sem perder a imagem nem a ordem
	ask("qwen3-vl-2b", `{"role":"user","content":"um"},{"role":"user","content":[`+img(red)+`]},{"role":"user","content":"dois"}`)
	h = tt.got[len(tt.got)-1]
	if len(h) != 1 || len(h[0].Parts) != 3 || h[0].Parts[0].Text != "um" || h[0].Parts[1].Image == "" || h[0].Parts[2].Text != "dois" {
		t.Errorf("juntou errado: %+v", h)
	}
	// carregada com a visao, ela tambem responde texto sem recarregar
	opens := len(tt.opens)
	if ask("qwen3-vl-2b", `{"role":"user","content":"oi"}`); len(tt.opens) != opens {
		t.Errorf("recarregou para texto: %v", tt.opens)
	}

	// "lembra que" vale tambem na mensagem com imagem, e so o texto e guardado
	ask("qwen3-vl-2b", `{"role":"user","content":[`+img(red)+`,{"type":"text","text":"lembra que meu nome é Ana"}]}`)
	if m := memory.Load(tt.s.R.Home); len(m) != 1 || m[0] != "Meu nome é Ana" {
		t.Errorf("memoria: %q", m)
	}

	resp, err := http.Get(tt.srv.URL + "/v1/models")
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	var ml struct{ Data []modelInfo }
	json.NewDecoder(resp.Body).Decode(&ml)
	sees := map[string]bool{}
	for _, m := range ml.Data {
		sees[m.ID] = m.Info.Visao
	}
	if !sees["qwen3-vl-2b"] || !sees["gemma4-12b"] || sees["qwen3-4b"] {
		t.Errorf("models: %v", sees)
	}
}

// O que a IA nao vai receber tem que dar erro 400, nunca silencio.
func TestImagemRecusada(t *testing.T) {
	tt := newTester(t)
	ok := img(dataURL(color.White))
	for name, c := range map[string]struct{ model, extra, role, parts, msg string }{
		"ia sem visao":    {"qwen3-4b", "", "user", ok, "qwen3-vl-2b"},
		"url externa":     {"qwen3-vl-2b", "", "user", img("https://exemplo.com/a.png"), "base64"},
		"arquivo do pc":   {"qwen3-vl-2b", "", "user", img("file:///etc/passwd"), "base64"},
		"sem url":         {"qwen3-vl-2b", "", "user", `{"type":"image_url"}`, "base64"},
		"nao e imagem":    {"qwen3-vl-2b", "", "user", img("data:image/png;base64,b2k="), "PNG ou JPG"},
		"audio":           {"qwen3-vl-2b", "", "user", `{"type":"input_audio","input_audio":{"data":"AA","format":"wav"}}`, "audio"},
		"audio com texto": {"qwen3-4b", "", "user", `{"type":"text","text":"ouve"},{"type":"input_audio","input_audio":{}}`, "audio"},
		"arquivo":         {"qwen3-vl-2b", "", "user", `{"type":"file","file":{}}`, "file"},
		"muitas":          {"qwen3-vl-2b", "", "user", strings.Repeat(ok+",", 8) + ok, "8 imagens"},
		"no system":       {"qwen3-vl-2b", "", "system", ok, "usuario"},
		"treinada":        {"gemma4-e2b+x", "", "user", ok, "treinadas"},
		"ajuste":          {"gemma4-e2b", `"open_llms":{"ajuste":1},`, "user", ok, "ajuste"},
	} {
		for _, stream := range []string{"true", "false"} {
			code, body := tt.post(t, `{"model":"`+c.model+`",`+c.extra+`"stream":`+stream+`,"messages":[{"role":"`+c.role+`","content":[`+c.parts+`]},{"role":"user","content":"oi"}]}`)
			if code != 400 || !strings.Contains(body, c.msg) {
				t.Errorf("%s (stream %s): %d %s", name, stream, code, body)
			}
		}
	}
	if len(tt.opens) != 0 {
		t.Errorf("carregou IA para um pedido recusado: %v", tt.opens)
	}
	// o que ja funcionava antes continua: content null e recusas no historico
	if code, body := tt.post(t, `{"model":"qwen3-4b","messages":[{"role":"user","content":"a"},{"role":"assistant","content":null},
		{"role":"user","content":"b"},{"role":"assistant","content":[{"type":"refusal","refusal":"nao"}]},{"role":"user","content":[{"text":"c"}]}]}`); code != 200 {
		t.Errorf("historico comum: %d %s", code, body)
	}
}
