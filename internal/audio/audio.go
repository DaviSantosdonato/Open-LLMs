// Package audio le gravacoes e deixa no formato que as IAs de fala entendem:
// 16 mil amostras por segundo, um canal so.
package audio

import (
	"bufio"
	"bytes"
	"encoding/binary"
	"errors"
	"fmt"
	"io"
	"math"

	"github.com/hajimehoshi/go-mp3"
	"github.com/jfreymuth/oggvorbis"
	"github.com/mewkiz/flac"
	"github.com/pion/opus"
	"github.com/pion/opus/pkg/oggreader"
)

// Rate sao as amostras por segundo que as IAs de fala usam.
const Rate = 16000

// maxSecs evita encher a memoria com um arquivo comprimido malicioso.
const maxSecs = 4 * 3600

var errLong = errors.New("o áudio passa de 4 horas: corte em partes menores")

// Read le WAV, MP3, FLAC e OGG (Opus, como os do WhatsApp, e Vorbis). O
// formato vem do conteudo, nao do nome do arquivo.
func Read(b []byte) ([]float32, error) {
	var pcm []float32
	var err error
	switch {
	case len(b) < 12:
		return nil, errors.New("o arquivo de áudio está vazio")
	case bytes.HasPrefix(b, []byte("RIFF")) && string(b[8:12]) == "WAVE":
		pcm, err = readWAV(b)
	case bytes.HasPrefix(b, []byte("fLaC")):
		pcm, err = readFLAC(b)
	case bytes.HasPrefix(b, []byte("OggS")):
		if bytes.Contains(b[:min(len(b), 200)], []byte("OpusHead")) {
			pcm, err = readOpus(b)
		} else {
			pcm, err = readVorbis(b)
		}
	case bytes.HasPrefix(b, []byte("ID3")), b[0] == 0xff && b[1]&0xe0 == 0xe0 && b[1]&0x06 != 0:
		pcm, err = readMP3(b)
	case string(b[4:8]) == "ftyp":
		return nil, errors.New("ainda não sei ler M4A/MP4: converta para MP3, WAV, FLAC ou OGG")
	default:
		return nil, errors.New("não conheço este formato de áudio: use MP3, WAV, FLAC ou OGG")
	}
	if errors.Is(err, errLong) {
		return nil, err
	}
	if err != nil {
		return nil, fmt.Errorf("não consegui ler o áudio: %w", err)
	}
	if len(pcm) < Rate/10 {
		return nil, errors.New("o áudio está vazio ou é curto demais")
	}
	return pcm, nil
}

// mixer junta os canais e muda para Rate conforme as amostras chegam.
type mixer struct {
	in, ch int
	taps   []float32 // filtro que tira os agudos que Rate nao comporta
	buf    []float32 // entrada ja em um canal
	out    []float32
	pos    float64 // onde a proxima amostra de saida cai em buf
}

func newMixer(rate, ch int) (*mixer, error) {
	if rate < 4000 || rate > 384000 || ch < 1 || ch > 8 {
		return nil, fmt.Errorf("%d Hz com %d canais não é um áudio que eu saiba ler", rate, ch)
	}
	m := &mixer{in: rate, ch: ch}
	if rate > Rate {
		cut := 0.46 * Rate / float64(rate)
		half := int(math.Ceil(12 * float64(rate) / Rate))
		var sum float64
		w := make([]float64, 2*half+1)
		for i := range w {
			x := float64(i - half)
			s := 2 * cut
			if x != 0 {
				s = math.Sin(2*math.Pi*cut*x) / (math.Pi * x)
			}
			w[i] = s * (0.5 + 0.5*math.Cos(math.Pi*x/float64(half+1)))
			sum += w[i]
		}
		for _, v := range w {
			m.taps = append(m.taps, float32(v/sum))
		}
		m.buf = make([]float32, half) // silencio antes do comeco
	}
	return m, nil
}

// add recebe amostras com os canais intercalados.
func (m *mixer) add(s []float32) error {
	for i := 0; i+m.ch <= len(s); i += m.ch {
		var v float32
		for _, x := range s[i : i+m.ch] {
			v += x
		}
		m.buf = append(m.buf, v/float32(m.ch))
	}
	m.run()
	if len(m.out) > maxSecs*Rate {
		return errLong
	}
	return nil
}

func (m *mixer) run() {
	step := float64(m.in) / Rate
	n := max(len(m.taps), 1)
	for int(m.pos)+n+1 <= len(m.buf) {
		i, f := int(m.pos), float32(m.pos-math.Floor(m.pos))
		m.out = append(m.out, m.at(i)*(1-f)+m.at(i+1)*f)
		m.pos += step
	}
	if i := int(m.pos); i > 1<<16 {
		m.buf = append(m.buf[:0], m.buf[i:]...)
		m.pos -= float64(i)
	}
}

func (m *mixer) at(i int) float32 {
	if m.taps == nil {
		return m.buf[i]
	}
	var v float32
	for k, t := range m.taps {
		v += t * m.buf[i+k]
	}
	return v
}

func (m *mixer) end() []float32 {
	m.buf = append(m.buf, make([]float32, len(m.taps)/2+1)...)
	m.run()
	return m.out
}

func readWAV(b []byte) ([]float32, error) {
	var format, ch, bits int
	var m *mixer
	for p := 12; p+8 <= len(b); {
		id, size := string(b[p:p+4]), int(binary.LittleEndian.Uint32(b[p+4:]))
		p += 8
		end := min(p+size, len(b)) // gravadores deixam o tamanho errado quando param no meio
		d := b[p:end]
		switch id {
		case "fmt ":
			if len(d) < 16 {
				return nil, errors.New("cabeçalho WAV incompleto")
			}
			format, ch, bits = int(binary.LittleEndian.Uint16(d)), int(binary.LittleEndian.Uint16(d[2:])), int(binary.LittleEndian.Uint16(d[14:]))
			if format == 0xfffe && len(d) >= 26 {
				format = int(binary.LittleEndian.Uint16(d[24:]))
			}
			var err error
			if m, err = newMixer(int(binary.LittleEndian.Uint32(d[4:])), ch); err != nil {
				return nil, err
			}
		case "data":
			if m == nil {
				return nil, errors.New("WAV sem cabeçalho")
			}
			get, n := sample(format, bits)
			if get == nil {
				return nil, fmt.Errorf("WAV de tipo %d com %d bits não é suportado", format, bits)
			}
			part := make([]float32, 0, 4096*ch)
			for i := 0; i+n <= len(d); i += n {
				part = append(part, get(d[i:]))
				if len(part) == cap(part) {
					if err := m.add(part); err != nil {
						return nil, err
					}
					part = part[:0]
				}
			}
			if err := m.add(part); err != nil {
				return nil, err
			}
			return m.end(), nil
		}
		p = end + size%2
	}
	return nil, errors.New("WAV sem som dentro")
}

func sample(format, bits int) (func([]byte) float32, int) {
	switch {
	case format == 1 && bits == 8:
		return func(b []byte) float32 { return (float32(b[0]) - 128) / 128 }, 1
	case format == 1 && bits == 16:
		return func(b []byte) float32 { return float32(int16(binary.LittleEndian.Uint16(b))) / (1 << 15) }, 2
	case format == 1 && bits == 24:
		return func(b []byte) float32 {
			return float32(int32(uint32(b[0])<<8|uint32(b[1])<<16|uint32(b[2])<<24)) / (1 << 31)
		}, 3
	case format == 1 && bits == 32:
		return func(b []byte) float32 { return float32(int32(binary.LittleEndian.Uint32(b))) / (1 << 31) }, 4
	case format == 3 && bits == 32:
		return func(b []byte) float32 { return math.Float32frombits(binary.LittleEndian.Uint32(b)) }, 4
	}
	return nil, 0
}

func readMP3(b []byte) ([]float32, error) {
	d, err := mp3.NewDecoder(bytes.NewReader(b))
	if err != nil {
		return nil, err
	}
	m, err := newMixer(d.SampleRate(), 2)
	if err != nil {
		return nil, err
	}
	r := bufio.NewReader(d)
	raw := make([]byte, 16384)
	for {
		n, err := io.ReadFull(r, raw)
		part := make([]float32, n/2)
		for i := range part {
			part[i] = float32(int16(binary.LittleEndian.Uint16(raw[2*i:]))) / (1 << 15)
		}
		if err := m.add(part); err != nil {
			return nil, err
		}
		if err != nil { // o fim, ou um pedaco estragado: vale o que ja leu
			return m.end(), nil
		}
	}
}

func readFLAC(b []byte) ([]float32, error) {
	st, err := flac.New(bytes.NewReader(b))
	if err != nil {
		return nil, err
	}
	defer st.Close()
	m, err := newMixer(int(st.Info.SampleRate), int(st.Info.NChannels))
	if err != nil {
		return nil, err
	}
	scale := float32(int64(1) << (st.Info.BitsPerSample - 1))
	for {
		f, err := st.ParseNext()
		if err == io.EOF {
			return m.end(), nil
		}
		if err != nil {
			return nil, err
		}
		if len(f.Subframes) != m.ch {
			return nil, errors.New("o número de canais muda no meio")
		}
		part := make([]float32, 0, int(f.BlockSize)*m.ch)
		for i := range int(f.BlockSize) {
			for _, s := range f.Subframes {
				part = append(part, float32(s.Samples[i])/scale)
			}
		}
		if err := m.add(part); err != nil {
			return nil, err
		}
	}
}

func readVorbis(b []byte) ([]float32, error) {
	d, err := oggvorbis.NewReader(bytes.NewReader(b))
	if err != nil {
		return nil, err
	}
	m, err := newMixer(d.SampleRate(), d.Channels())
	if err != nil {
		return nil, err
	}
	part := make([]float32, 4096*d.Channels())
	for {
		n, err := d.Read(part)
		if err2 := m.add(part[:n]); err2 != nil {
			return nil, err2
		}
		if err == io.EOF {
			return m.end(), nil
		}
		if err != nil {
			return nil, err
		}
	}
}

func readOpus(b []byte) ([]float32, error) {
	r, head, err := oggreader.NewWith(bytes.NewReader(b))
	if err != nil {
		return nil, err
	}
	if head.ChannelMap != 0 {
		return nil, errors.New("Opus com mais de 2 canais não é suportado")
	}
	d, err := opus.NewDecoderWithOutput(Rate, 1)
	if err != nil {
		return nil, err
	}
	var out []float32
	frame := make([]float32, Rate*120/1000) // o maior pacote tem 120 ms
	for {
		p, _, err := r.ParseNextPacket()
		if err != nil { // o fim, ou uma gravacao cortada: vale o que ja leu
			break
		}
		if bytes.HasPrefix(p, []byte("OpusTags")) || len(p) == 0 {
			continue
		}
		n, err := d.DecodeToFloat32(p, frame)
		if err != nil {
			return nil, err
		}
		out = append(out, frame[:n]...)
		if len(out) > maxSecs*Rate {
			return nil, errLong
		}
	}
	// o comeco e so o aquecimento do codec (medido em 48 kHz)
	return out[min(int(head.PreSkip)*Rate/48000, len(out)):], nil
}

// Split corta a gravacao em partes de ate max segundos, nos pontos mais
// quietos, para nao cortar palavras no meio.
func Split(pcm []float32, max float64) [][]float32 {
	size := int(max * Rate)
	const win = Rate / 20 // 50 ms
	var out [][]float32
	for len(pcm) > size {
		// procura o silencio no ultimo terco
		best, at := math.Inf(1), size
		for i := size * 2 / 3; i+4*win <= size; i += win {
			var e float64
			for _, v := range pcm[i : i+4*win] {
				e += float64(v) * float64(v)
			}
			if e <= best {
				best, at = e, i+2*win
			}
		}
		out = append(out, pcm[:at])
		pcm = pcm[at:]
	}
	return append(out, pcm)
}

// Silent diz se nao da para ouvir nada: numa parte assim a IA inventa fala.
func Silent(pcm []float32) bool {
	const win = Rate / 20
	for i := 0; i < len(pcm); i += win {
		var e float64
		w := pcm[i:min(i+win, len(pcm))]
		for _, v := range w {
			e += float64(v) * float64(v)
		}
		if math.Sqrt(e/float64(len(w))) > 0.003 {
			return false
		}
	}
	return true
}

// WAV monta um arquivo WAV de 16 bits com as amostras.
func WAV(pcm []float32) []byte {
	n := len(pcm) * 2
	b := make([]byte, 0, 44+n)
	b = append(b, "RIFF"...)
	b = binary.LittleEndian.AppendUint32(b, uint32(36+n))
	b = append(b, "WAVEfmt "...)
	b = binary.LittleEndian.AppendUint32(b, 16)
	b = binary.LittleEndian.AppendUint16(b, 1)
	b = binary.LittleEndian.AppendUint16(b, 1)
	b = binary.LittleEndian.AppendUint32(b, Rate)
	b = binary.LittleEndian.AppendUint32(b, Rate*2)
	b = binary.LittleEndian.AppendUint16(b, 2)
	b = binary.LittleEndian.AppendUint16(b, 16)
	b = append(b, "data"...)
	b = binary.LittleEndian.AppendUint32(b, uint32(n))
	for _, v := range pcm {
		b = binary.LittleEndian.AppendUint16(b, uint16(int16(min(max(v, -1), 1)*32767)))
	}
	return b
}
