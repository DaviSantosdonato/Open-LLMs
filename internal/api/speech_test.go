package api

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"strings"
	"testing"
)

func TestFala(t *testing.T) {
	tt := newTester(t)
	var said []string
	broken := false
	tt.s.Say = func(_ context.Context, text string, voice []byte, _ progress) ([]byte, error) {
		if broken && len(said) == 1 {
			return nil, errors.New("quebrou")
		}
		said = append(said, text)
		return []byte{byte(len(said)), 0}, nil
	}
	post := func(route, body string) (int, []byte, error) {
		said = nil
		resp, err := http.Post(tt.srv.URL+route, "application/json", strings.NewReader(body))
		if err != nil {
			t.Fatal(err)
		}
		defer resp.Body.Close()
		b, err := io.ReadAll(resp.Body)
		return resp.StatusCode, b, err
	}
	text := `"input":"A primeira frase tem um tamanho bom para falar. A segunda custa R$ 5 e também é comprida."`

	code, b, _ := post("/v1/audio/speech", `{"model":"tts-1","voice":"nova",`+text+`}`)
	pcm, err := wavData(b)
	if code != 200 || err != nil || !bytes.Equal(pcm, []byte{1, 0, 2, 0}) {
		t.Fatalf("%d %v %v", code, err, pcm)
	}
	if len(said) != 2 || said[1] != "A segunda custa cinco reais e também é comprida." {
		t.Errorf("falou %q", said)
	}
	if _, b, _ = post("/v1/audio/speech", `{"response_format":"pcm",`+text+`}`); !bytes.Equal(b, []byte{1, 0, 2, 0}) {
		t.Errorf("pcm %v", b)
	}
	for body, want := range map[string]int{
		`{"input":""}`:                                   400,
		`{"input":"oi","voice":"ninguem"}`:               400,
		`{"input":"oi","response_format":"mp3"}`:         400,
		`{"input":"oi","speed":2}`:                       400,
		`{"input":"oi","model":"qwen3-4b"}`:              404,
		`{"input":"` + strings.Repeat("a", 20001) + `"}`: 400,
	} {
		if code, b, _ := post("/v1/audio/speech", body); code != want {
			t.Errorf("%.50s: %d %s", body, code, b)
		}
	}

	_, b, _ = post("/v1/falar", `{`+text+`}`)
	lines := bytes.Split(bytes.TrimSpace(b), []byte("\n"))
	var l struct {
		Wav           []byte
		Parte, Partes int
		Fim           bool
	}
	if len(lines) != 3 || json.Unmarshal(lines[1], &l) != nil || l.Parte != 2 || l.Partes != 2 {
		t.Fatalf("%s", b)
	}
	if p, err := wavData(l.Wav); err != nil || p[0] != 2 {
		t.Error(p, err)
	}

	broken = true
	if _, b, _ = post("/v1/falar", `{`+text+`}`); !bytes.Contains(b, []byte("quebrou")) || bytes.Contains(b, []byte(`"fim"`)) {
		t.Errorf("%s", b)
	}
	if code, _, _ = post("/v1/audio/speech", `{`+text+`}`); code != 500 {
		t.Error("devia falhar inteiro", code)
	}
	if _, _, err = post("/v1/audio/speech", `{"response_format":"pcm",`+text+`}`); err == nil {
		t.Error("um PCM cortado no meio pareceu completo")
	}
	for _, bad := range []string{"", "RIFF", "RIFF0000WAVE", "RIFF0000WAVEdata\xff\xff\xff\xff12"} {
		if _, err := wavData([]byte(bad)); err == nil {
			t.Errorf("aceitou %q", bad)
		}
	}
}

func TestAparaSilencio(t *testing.T) {
	pcm := make([]byte, 2*speechRate*5) // 1 s calado, 1 s de som, 3 s calado
	for i := speechRate; i < 2*speechRate; i++ {
		pcm[2*i+1] = 20
	}
	if got := float64(len(trim(pcm))) / 2 / speechRate; got < 1.3 || got > 1.5 {
		t.Errorf("ficou com %.2f s", got)
	}
	if len(trim(make([]byte, 1000))) != 0 || len(trim(nil)) != 0 {
		t.Error("silencio puro devia sumir")
	}
}
