// Package picture confere e prepara as imagens que vao para as IAs que veem:
// so PNG e JPG, com limite de tamanho, em pe e do tamanho que a CPU aguenta.
package picture

import (
	"bytes"
	"encoding/base64"
	"encoding/binary"
	"errors"
	"fmt"
	"image"
	"image/color"
	"image/jpeg"
	"image/png"
	"math"
	"strings"

	"golang.org/x/image/draw"
)

const (
	// MaxBytes e o tamanho maximo do arquivo de cada imagem.
	MaxBytes = 20 << 20
	// MaxSource e o maximo de pontos da imagem original (uma foto de 50 MP).
	MaxSource = 50_000_000
	// MaxPixels e quanto chega na IA: imagens maiores sao reduzidas. Cada
	// 32x32 pontos podem virar um token, entao isto da ate uns mil tokens.
	MaxPixels = 1024 * 1024
)

// FromDataURL le uma imagem no formato "data:image/png;base64,..." e devolve
// outra, ja preparada, no mesmo formato.
func FromDataURL(s string) (string, error) {
	head, data, ok := strings.Cut(s, ",")
	if !ok || !strings.HasPrefix(strings.ToLower(head), "data:") {
		return "", errors.New("a imagem precisa vir dentro do pedido, como data:image/png;base64,... (enderecos da internet e caminhos de arquivo nao sao aceitos)")
	}
	if !strings.HasSuffix(strings.ToLower(head), ";base64") {
		return "", errors.New("a imagem precisa estar em base64 (data:image/png;base64,...)")
	}
	if base64.StdEncoding.DecodedLen(len(data)) > MaxBytes+3 {
		return "", errTooBig
	}
	raw, err := base64.StdEncoding.DecodeString(data)
	if err != nil {
		raw, err = base64.RawStdEncoding.DecodeString(data)
	}
	if err != nil {
		return "", errors.New("o base64 da imagem esta quebrado")
	}
	b, err := Prepare(raw)
	if err != nil {
		return "", err
	}
	return "data:image/png;base64," + base64.StdEncoding.EncodeToString(b), nil
}

var errTooBig = fmt.Errorf("a imagem passa do limite de %d MB", MaxBytes>>20)

// Prepare confere os bytes de um PNG ou JPG e devolve um PNG em pe, com fundo
// branco no lugar da transparencia e no maximo MaxPixels pontos.
func Prepare(raw []byte) ([]byte, error) {
	if len(raw) > MaxBytes {
		return nil, errTooBig
	}
	var decode func([]byte) (image.Image, error)
	var cfg image.Config
	var err error
	turn := 1
	switch {
	case bytes.HasPrefix(raw, []byte("\x89PNG\r\n\x1a\n")):
		cfg, err = png.DecodeConfig(bytes.NewReader(raw))
		decode = func(b []byte) (image.Image, error) { return png.Decode(bytes.NewReader(b)) }
	case bytes.HasPrefix(raw, []byte("\xff\xd8\xff")):
		cfg, err = jpeg.DecodeConfig(bytes.NewReader(raw))
		decode = func(b []byte) (image.Image, error) { return jpeg.Decode(bytes.NewReader(b)) }
		turn = orientation(raw)
	default:
		return nil, errors.New("formato de imagem nao aceito: mande PNG ou JPG")
	}
	if err != nil {
		return nil, fmt.Errorf("a imagem esta quebrada: %w", err)
	}
	// confere o tamanho antes de abrir: um arquivo pequeno pode virar uma imagem gigante
	if cfg.Width <= 0 || cfg.Height <= 0 || int64(cfg.Width)*int64(cfg.Height) > MaxSource {
		return nil, fmt.Errorf("a imagem tem %dx%d pontos; o limite e %d milhoes", cfg.Width, cfg.Height, MaxSource/1_000_000)
	}
	src, err := decode(raw)
	if err != nil {
		return nil, fmt.Errorf("a imagem esta quebrada: %w", err)
	}
	w, h := fit(cfg.Width, cfg.Height)
	dst := image.NewRGBA(image.Rect(0, 0, w, h))
	draw.Draw(dst, dst.Bounds(), image.NewUniform(color.White), image.Point{}, draw.Src)
	if w == cfg.Width && h == cfg.Height {
		draw.Draw(dst, dst.Bounds(), src, src.Bounds().Min, draw.Over)
	} else {
		draw.CatmullRom.Scale(dst, dst.Bounds(), src, src.Bounds(), draw.Over, nil)
	}
	var out bytes.Buffer
	enc := png.Encoder{CompressionLevel: png.BestSpeed}
	if err := enc.Encode(&out, upright(dst, turn)); err != nil {
		return nil, err
	}
	return out.Bytes(), nil
}

// fit reduz w x h, sem mudar a proporcao, ate caber em MaxPixels.
func fit(w, h int) (int, int) {
	if w*h <= MaxPixels {
		return w, h
	}
	k := math.Sqrt(float64(MaxPixels) / float64(w*h))
	return max(1, int(float64(w)*k)), max(1, int(float64(h)*k))
}

// upright desfaz o giro que a camera anotou na foto (EXIF, de 1 a 8).
func upright(m *image.RGBA, turn int) *image.RGBA {
	if turn < 2 || turn > 8 {
		return m
	}
	w, h := m.Bounds().Dx(), m.Bounds().Dy()
	ow, oh := w, h
	if turn >= 5 {
		ow, oh = h, w
	}
	out := image.NewRGBA(image.Rect(0, 0, ow, oh))
	for y := 0; y < oh; y++ {
		for x := 0; x < ow; x++ {
			var sx, sy int
			switch turn {
			case 2:
				sx, sy = w-1-x, y
			case 3:
				sx, sy = w-1-x, h-1-y
			case 4:
				sx, sy = x, h-1-y
			case 5:
				sx, sy = y, x
			case 6:
				sx, sy = y, h-1-x
			case 7:
				sx, sy = w-1-y, h-1-x
			case 8:
				sx, sy = w-1-y, x
			}
			out.SetRGBA(x, y, m.RGBAAt(sx, sy))
		}
	}
	return out
}

// orientation le no JPG como a camera estava virada; 1 e o normal.
func orientation(b []byte) int {
	for i := 2; i+4 <= len(b) && b[i] == 0xff; {
		kind, n := b[i+1], int(binary.BigEndian.Uint16(b[i+2:]))
		if kind == 0xda || n < 2 || i+2+n > len(b) { // comecou a imagem
			return 1
		}
		seg := b[i+4 : i+2+n]
		i += 2 + n
		if kind != 0xe1 || !bytes.HasPrefix(seg, []byte("Exif\x00\x00")) {
			continue
		}
		t := seg[6:]
		if len(t) < 8 {
			return 1
		}
		var o binary.ByteOrder = binary.LittleEndian
		if t[0] == 'M' {
			o = binary.BigEndian
		}
		at := int64(o.Uint32(t[4:]))
		if at+2 > int64(len(t)) {
			return 1
		}
		for k, p := 0, at+2; k < int(o.Uint16(t[at:])) && p+12 <= int64(len(t)); k, p = k+1, p+12 {
			if o.Uint16(t[p:]) == 0x0112 {
				if v := int(o.Uint16(t[p+8:])); v >= 1 && v <= 8 {
					return v
				}
				return 1
			}
		}
		return 1
	}
	return 1
}
