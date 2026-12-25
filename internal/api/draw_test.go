package api

import (
	"context"
	"errors"
	"io"
	"net/http"
	"strings"
	"testing"
)

func TestCriaImagem(t *testing.T) {
	tt := newTester(t)
	var got Drawing
	var broken error
	tt.s.Draw = func(_ context.Context, d Drawing, prog progress) (string, error) {
		got = d
		prog("Desenhando", 1, 4)
		return "aW1n", broken
	}
	post := func(route, body string) (int, string) {
		resp, err := http.Post(tt.srv.URL+route, "application/json", strings.NewReader(body))
		if err != nil {
			t.Fatal(err)
		}
		defer resp.Body.Close()
		b, _ := io.ReadAll(resp.Body)
		return resp.StatusCode, string(b)
	}
	code, b := post("/v1/images/generations", `{"prompt":" a cat ","size":"768x512","seed":7,"n":1}`)
	if code != 200 || !strings.Contains(b, `"b64_json":"aW1n"`) || got != (Drawing{"a cat", 768, 512, 7}) {
		t.Fatalf("%d %s %+v", code, b, got)
	}
	code, b = post("/v1/desenhar", `{"prompt":"um gato"}`)
	if code != 200 || !strings.Contains(b, "Desenhando") || !strings.Contains(b, `"imagem":"aW1n"`) || got.Width != 512 {
		t.Fatalf("%d %s", code, b)
	}
	for body, want := range map[string]int{
		`{"prompt":" "}`:                          400,
		`{"prompt":"a","size":"1024x1024"}`:       400,
		`{"prompt":"a","n":2}`:                    400,
		`{"prompt":"a","response_format":"url"}`:  400,
		`{"prompt":"a","model":"qwen3-4b"}`:       404,
		`{"prompt":"uma mulher nua"}`:             400,
		`{"prompt":"Naked person"}`:               400,
		`{"prompt":"um numero na nuvem, sextou"}`: 200,
	} {
		if code, b := post("/v1/images/generations", body); code != want {
			t.Errorf("%s: %d %s", body, code, b)
		}
	}
	broken = errors.New("quebrou")
	if code, _ := post("/v1/images/generations", `{"prompt":"a"}`); code != 500 {
		t.Error(code)
	}
	if _, b := post("/v1/desenhar", `{"prompt":"a"}`); !strings.Contains(b, `"erro":"quebrou"`) {
		t.Error(b)
	}
}
