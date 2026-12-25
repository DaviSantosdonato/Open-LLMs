package audio

import (
	"math"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// tone diz a forca de uma frequencia (Goertzel) no meio da gravacao.
func tone(pcm []float32, hz float64) float64 {
	pcm = pcm[len(pcm)/4 : len(pcm)*3/4]
	var re, im float64
	for i, v := range pcm {
		a := 2 * math.Pi * hz * float64(i) / Rate
		re += float64(v) * math.Cos(a)
		im += float64(v) * math.Sin(a)
	}
	return 2 * math.Hypot(re, im) / float64(len(pcm))
}

func TestLeCadaFormato(t *testing.T) {
	for _, f := range []string{"tom.opus", "tom.mp3", "tom.flac", "tom.ogg"} {
		b, err := os.ReadFile(filepath.Join("testdata", f))
		if err != nil {
			t.Fatal(err)
		}
		pcm, err := Read(b)
		if err != nil {
			t.Errorf("%s: %v", f, err)
			continue
		}
		if s := float64(len(pcm)) / Rate; math.Abs(s-1.5) > 0.12 {
			t.Errorf("%s: %.2f s, devia ter 1,5", f, s)
		}
		if a, b := tone(pcm, 440), tone(pcm, 700); a < 0.08 || b > a/20 {
			t.Errorf("%s: o tom saiu errado: 440 Hz %.3f, 700 Hz %.3f", f, a, b)
		}
		// cortado no meio: nao pode travar nem quebrar
		Read(b[:len(b)/2])
	}
	b, _ := os.ReadFile("testdata/tom.m4a")
	if _, err := Read(b); err == nil || !strings.Contains(err.Error(), "M4A") {
		t.Error("m4a:", err)
	}
	for _, s := range []string{"", "nada disso é um som", "RIFF0000WAVE", "OggSxxxxxxxxxxxxxxxxxxxxxxxx", "ID3xxxxxxxxxxxxx"} {
		if _, err := Read([]byte(s)); err == nil {
			t.Errorf("aceitou %q", s)
		}
	}
}

func TestWAVEReamostragem(t *testing.T) {
	pcm := make([]float32, Rate)
	for i := range pcm {
		pcm[i] = float32(0.5 * math.Sin(2*math.Pi*300*float64(i)/Rate))
	}
	got, err := Read(WAV(pcm))
	if err != nil || len(got) < Rate-2 || math.Abs(tone(got, 300)-0.5) > 0.01 {
		t.Fatal("ida e volta:", len(got), err)
	}
	// 11 kHz gravado a 48 kHz viraria 5 kHz sem o filtro
	m, _ := newMixer(48000, 1)
	in := make([]float32, 48000)
	for i := range in {
		in[i] = float32(math.Sin(2 * math.Pi * 11000 * float64(i) / 48000))
	}
	m.add(in)
	if a := tone(m.end(), 5000); a > 0.02 {
		t.Errorf("agudo virou grave: %.3f", a)
	}
}

func TestSplitCortaNoSilencio(t *testing.T) {
	pcm := make([]float32, 50*Rate)
	for i := range pcm {
		if i < 25*Rate || i > 26*Rate { // um segundo quieto aos 25 s
			pcm[i] = float32(0.3 * math.Sin(float64(i)/7))
		}
	}
	p := Split(pcm, 30)
	if at := float64(len(p[0])) / Rate; len(p) != 2 || at < 25 || at > 26 {
		t.Errorf("%d partes, corte em %.1f s", len(p), at)
	}
	if n := len(p[0]) + len(p[1]); n != len(pcm) {
		t.Errorf("sumiram %d amostras", len(pcm)-n)
	}
	if Silent(pcm) || !Silent(make([]float32, Rate)) {
		t.Error("silencio")
	}
}
