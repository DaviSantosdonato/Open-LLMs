package picture

import (
	"bytes"
	"encoding/base64"
	"encoding/binary"
	"hash/crc32"
	"image"
	"image/color"
	"image/jpeg"
	"image/png"
	"strings"
	"testing"
)

func pic(w, h int, at func(x, y int) color.Color) image.Image {
	m := image.NewNRGBA(image.Rect(0, 0, w, h))
	for y := 0; y < h; y++ {
		for x := 0; x < w; x++ {
			m.Set(x, y, at(x, y))
		}
	}
	return m
}

func pngOf(m image.Image) []byte {
	var b bytes.Buffer
	png.Encode(&b, m)
	return b.Bytes()
}

func open(t *testing.T, b []byte) image.Image {
	t.Helper()
	m, err := png.Decode(bytes.NewReader(b))
	if err != nil {
		t.Fatal(err)
	}
	return m
}

func reddish(c color.Color) bool {
	r, g, b, _ := c.RGBA()
	return r > 0xc000 && g < 0x4000 && b < 0x4000
}

func TestReduzEPoeFundoBranco(t *testing.T) {
	b, err := Prepare(pngOf(pic(3000, 1500, func(x, y int) color.Color {
		if x < 1500 {
			return color.NRGBA{255, 0, 0, 255}
		}
		return color.NRGBA{0, 0, 0, 0} // transparente
	})))
	if err != nil {
		t.Fatal(err)
	}
	m := open(t, b)
	w, h := m.Bounds().Dx(), m.Bounds().Dy()
	if w*h > MaxPixels || w*h < MaxPixels*9/10 || w/h != 2 && w/h != 1 {
		t.Errorf("tamanho %dx%d", w, h)
	}
	if !reddish(m.At(w/4, h/2)) {
		t.Errorf("perdeu a cor: %v", m.At(w/4, h/2))
	}
	if r, g, bl, _ := m.At(w*3/4, h/2).RGBA(); r != 0xffff || g != 0xffff || bl != 0xffff {
		t.Errorf("o transparente nao ficou branco")
	}
	// a pequena fica do mesmo tamanho
	b, _ = Prepare(pngOf(pic(20, 10, func(x, y int) color.Color { return color.White })))
	if s := open(t, b).Bounds().Size(); s != image.Pt(20, 10) {
		t.Errorf("mexeu na pequena: %v", s)
	}
}

// uma foto deitada com o aviso "vire" da camera chega em pe
func TestFotoViradaPelaCamera(t *testing.T) {
	var j bytes.Buffer
	jpeg.Encode(&j, pic(64, 32, func(x, y int) color.Color { // vermelho na esquerda
		if x < 32 {
			return color.NRGBA{255, 0, 0, 255}
		}
		return color.NRGBA{0, 0, 255, 255}
	}), &jpeg.Options{Quality: 95})
	com := func(turn byte) []byte {
		exif := append([]byte("\xff\xe1\x00\x22Exif\x00\x00MM\x00\x2a\x00\x00\x00\x08\x00\x01\x01\x12\x00\x03\x00\x00\x00\x01\x00"), turn, 0, 0, 0, 0, 0, 0)
		return append(append([]byte("\xff\xd8"), exif...), j.Bytes()[2:]...)
	}
	for turn, red := range map[byte]image.Point{1: {8, 16}, 3: {56, 16}, 6: {16, 8}, 8: {16, 56}} {
		b, err := Prepare(com(turn))
		if err != nil {
			t.Fatal(err)
		}
		m := open(t, b)
		if (m.Bounds().Dy() == 64) != (turn >= 5) || !reddish(m.At(red.X, red.Y)) {
			t.Errorf("giro %d: %v, cor %v", turn, m.Bounds().Size(), m.At(red.X, red.Y))
		}
	}
}

func TestRecusa(t *testing.T) {
	ok := pngOf(pic(8, 8, func(x, y int) color.Color { return color.White }))
	url := func(b []byte) string { return "data:image/png;base64," + base64.StdEncoding.EncodeToString(b) }
	if s, err := FromDataURL(url(ok)); err != nil || !strings.HasPrefix(s, "data:image/png;base64,") {
		t.Fatalf("a boa: %v", err)
	}
	// diz que tem 60000x60000 pontos num arquivo de poucos bytes
	bomb := append([]byte(nil), ok...)
	copy(bomb[16:], "\x00\x00\xea\x60\x00\x00\xea\x60")
	binary.BigEndian.PutUint32(bomb[29:], crc32.ChecksumIEEE(bomb[12:29]))
	for name, c := range map[string]struct{ in, msg string }{
		"internet":    {"https://exemplo.com/a.png", "nao sao aceitos"},
		"caminho":     {"/etc/passwd", "nao sao aceitos"},
		"sem b64":     {"data:image/png,abc", "base64"},
		"b64 ruim":    {"data:image/png;base64,@@@", "quebrado"},
		"gif":         {url([]byte("GIF89a.......")), "PNG ou JPG"},
		"vazia":       {url(nil), "PNG ou JPG"},
		"pela metade": {url(ok[:len(ok)/2]), "quebrada"},
		"gigante":     {url(bomb), "milhoes"},
		"pesada":      {url(make([]byte, MaxBytes+10)), "limite"},
	} {
		if _, err := FromDataURL(c.in); err == nil || !strings.Contains(err.Error(), c.msg) {
			t.Errorf("%s: %v", name, err)
		}
	}
}
