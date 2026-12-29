package convert

import (
	"fmt"
	"io"
	"math"
	"strings"

	"github.com/OpenWorld-lab/Open-LLMs/gguf"
)

// GPT-OSS da OpenAI: especialistas (MoE) guardados em MXFP4, 4 bits por peso
// com um expoente a cada 32. O arquivo original ja vem assim, e o GGUF tem o
// mesmo formato: so muda a ordem dos bytes, sem perder nada.

// gptossNames: os nomes que so o GPT-OSS usa (a post_attention_layernorm nao
// e a do Llama).
var gptossNames = map[string]string{
	"post_attention_layernorm.weight": "post_attention_norm.weight",
	"self_attn.o_proj.bias":           "attn_output.bias",
	"self_attn.sinks":                 "attn_sinks.weight",
	"mlp.router.weight":               "ffn_gate_inp.weight",
	"mlp.router.bias":                 "ffn_gate_inp.bias",
}

// gptossKVs: os especialistas, a janela da atencao e o YaRN.
func gptossKVs(c *hfConfig) ([]gguf.KV, error) {
	a := c.Arch
	experts, used := cfgInt(c, "num_local_experts", 0), cfgInt(c, "num_experts_per_tok", cfgInt(c, "experts_per_token", 0))
	window := cfgInt(c, "sliding_window", 0)
	if experts == 0 || used == 0 || window == 0 {
		return nil, fmt.Errorf("config.json do GPT-OSS sem num_local_experts, num_experts_per_tok ou sliding_window")
	}
	kv := []gguf.KV{
		{Key: a + ".expert_count", Val: uint32(experts)},
		{Key: a + ".expert_used_count", Val: uint32(used)},
		{Key: a + ".expert_feed_forward_length", Val: uint32(c.FF)},
		{Key: a + ".attention.sliding_window", Val: uint32(window)},
	}
	if c.RopeScale["rope_type"] != "yarn" {
		return kv, nil // outro tipo: Convert confere
	}
	f := func(k string, def float64) float64 {
		if v, ok := c.RopeScale[k].(float64); ok {
			return v
		}
		return def
	}
	return append(kv,
		gguf.KV{Key: a + ".rope.scaling.type", Val: "yarn"},
		gguf.KV{Key: a + ".rope.scaling.factor", Val: float32(f("factor", 32))},
		gguf.KV{Key: a + ".rope.scaling.original_context_length", Val: uint32(f("original_max_position_embeddings", 4096))},
		gguf.KV{Key: a + ".rope.scaling.yarn_beta_fast", Val: float32(f("beta_fast", 32))},
		gguf.KV{Key: a + ".rope.scaling.yarn_beta_slow", Val: float32(f("beta_slow", 1))},
	), nil
}

const expertsMark = ".mlp.experts."

// gptossExperts converte um tensor de especialistas. O gate_up_proj traz duas
// matrizes intercaladas linha a linha: as pares sao o gate e as impares, o up.
// Le e grava um especialista por vez, para caber na memoria.
func gptossExperts(st *stModel, name string, t *stTensor, qt gguf.GGMLType) ([]gguf.WTensor, error) {
	m := layerRe.FindStringSubmatch(name)
	if m == nil {
		return nil, fmt.Errorf("tensor %s nao reconhecido", name)
	}
	piece := name[strings.Index(name, expertsMark)+len(expertsMark):]
	// algumas IAs modificadas saem com o sufixo repetido
	base := strings.TrimSuffix(piece, "_blocks")
	base = strings.TrimSuffix(base, "_blocks")
	kind := "weight"
	switch {
	case strings.HasSuffix(piece, "_scales"):
		return nil, nil // vai junto com o _blocks
	case strings.HasSuffix(piece, "_bias"):
		base, kind = strings.TrimSuffix(piece, "_bias"), "bias"
	case strings.HasSuffix(piece, "_blocks"):
		kind = "blocks"
	}
	var outs []string // o nome de cada matriz intercalada
	switch base {
	case "down_proj":
		outs = []string{"ffn_down_exps"}
	case "gate_up_proj":
		outs = []string{"ffn_gate_exps", "ffn_up_exps"}
	default:
		return nil, fmt.Errorf("tensor %s nao reconhecido", name)
	}
	k := len(outs)
	bad := fmt.Errorf("tensor %s com formato inesperado %v", name, t.Shape)
	for _, d := range t.Shape {
		if d <= 0 {
			return nil, bad
		}
	}
	var ts []gguf.WTensor
	add := func(i int, suffix string, dims []uint64, typ gguf.GGMLType, fill func(w io.Writer) error) {
		ts = append(ts, gguf.WTensor{Name: "blk." + m[1] + "." + outs[i] + suffix, Dims: dims, Type: typ, Fill: fill})
	}
	switch kind {
	case "bias": // [especialistas, linhas*k]
		if len(t.Shape) != 2 || t.Shape[1]%k != 0 {
			return nil, bad
		}
		for i := range outs {
			add(i, ".bias", []uint64{uint64(t.Shape[1] / k), uint64(t.Shape[0])}, gguf.TypeF32, func(w io.Writer) error {
				x, err := t.float32s()
				if err != nil {
					return err
				}
				y := make([]float32, 0, len(x)/k)
				for j := i; j < len(x); j += k {
					y = append(y, x[j])
				}
				return writeF32(w, y)
			})
		}
	case "blocks": // [especialistas, linhas*k, blocos, 16], mais um expoente por bloco
		scales := strings.TrimSuffix(name, "_blocks") + "_scales"
		s := st.tensors[scales]
		if s == nil {
			return nil, fmt.Errorf("falta o tensor %s", scales)
		}
		if len(t.Shape) != 4 || t.Shape[3] != 16 || t.Shape[1]%k != 0 || t.DType != "U8" || s.DType != "U8" ||
			t.size != int64(t.elems()) || s.size*16 != t.size {
			return nil, bad
		}
		ne, rows, nb := t.Shape[0], t.Shape[1], t.Shape[2]
		for i := range outs {
			add(i, ".weight", []uint64{uint64(nb * 32), uint64(rows / k), uint64(ne)}, gguf.TypeMXFP4, func(w io.Writer) error {
				q, e := make([]byte, rows*nb*16), make([]byte, rows*nb)
				out := make([]byte, rows/k*nb*17)
				for x := 0; x < ne; x++ {
					if err := t.readAt(q, int64(x*len(q))); err != nil {
						return err
					}
					if err := s.readAt(e, int64(x*len(e))); err != nil {
						return err
					}
					o := out
					for r := i; r < rows; r += k {
						for b := r * nb; b < (r+1)*nb; b++ {
							o[0] = e[b]
							repackMXFP4(q[b*16:b*16+16], o[1:17])
							o = o[17:]
						}
					}
					if _, err := w.Write(out); err != nil {
						return err
					}
				}
				return nil
			})
		}
	default: // pesos soltos, como nas IAs ajustadas: [especialistas, entrada, linhas*k]
		if len(t.Shape) != 3 || t.Shape[2]%k != 0 {
			return nil, bad
		}
		ne, in, rows := t.Shape[0], t.Shape[1], t.Shape[2]
		typ := qt
		if qt == gguf.TypeQ4_0 || qt == gguf.TypeQ4_K {
			typ = gguf.TypeMXFP4 // o formato em que o GPT-OSS foi treinado
		}
		if be, _, _ := typ.BlockInfo(); in%be != 0 {
			typ = gguf.TypeF16
		}
		for i := range outs {
			add(i, ".weight", []uint64{uint64(in), uint64(rows / k), uint64(ne)}, typ, func(w io.Writer) error {
				y := make([]float32, rows/k*in)
				for x := 0; x < ne; x++ {
					v, err := t.float32sAt(x*in*rows, in*rows)
					if err != nil {
						return err
					}
					for r := i; r < rows; r += k { // vira a matriz: [entrada, linha] -> [linha, entrada]
						row := y[r/k*in:]
						for c := 0; c < in; c++ {
							row[c] = v[c*rows+r]
						}
					}
					if err := writeTensor(w, y, typ); err != nil {
						return err
					}
				}
				return nil
			})
		}
	}
	return ts, nil
}

// repackMXFP4 troca a ordem dos 32 numeros de 4 bits: no original eles vem em
// fila; no GGUF, o byte j junta o numero j e o j+16.
func repackMXFP4(in, out []byte) {
	at := func(i int) byte { return in[i/2] >> (4 * (i % 2)) & 15 }
	for j := 0; j < 16; j++ {
		out[j] = at(j) | at(j+16)<<4
	}
}

// os 8 valores do MXFP4; o bit 3 e o sinal
var mxfp4Values = [8]float32{0, 0.5, 1, 1.5, 2, 3, 4, 6}

// quantMXFP4 comprime x (multiplo de 32) em blocos MXFP4. Pesos que ja vieram
// de um MXFP4 voltam iguais.
func quantMXFP4(x []float32, out []byte) {
	for b := 0; b < len(x)/32; b++ {
		v, o := x[b*32:b*32+32], out[b*17:b*17+17]
		var amax float64
		for _, f := range v {
			amax = max(amax, math.Abs(float64(f)))
		}
		clear(o)
		if amax == 0 {
			continue
		}
		// o maior numero do bloco cai entre 4 e 8 vezes a escala
		e := min(max(math.Ilogb(amax)-2+127, 0), 254)
		o[0] = byte(e)
		scale := math.Ldexp(1, 127-e)
		for j, f := range v {
			a := float32(math.Abs(float64(f)) * scale)
			q := byte(0)
			for q < 7 && a > (mxfp4Values[q]+mxfp4Values[q+1])/2 {
				q++
			}
			if f < 0 {
				q |= 8
			}
			o[1+j%16] |= q << (4 * (j / 16))
		}
	}
}
