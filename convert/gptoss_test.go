package convert

import (
	"bytes"
	"encoding/binary"
	"encoding/json"
	"math"
	"math/rand"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/OpenWorld-lab/Open-LLMs/gguf"
)

// dequantMXFP4 le um bloco como o llama.cpp.
func dequantMXFP4(b []byte) []float32 {
	y := make([]float32, 32)
	scale := float32(math.Ldexp(1, int(b[0])-127))
	for j := range y {
		q := b[1+j%16] >> (4 * (j / 16)) & 15
		y[j] = mxfp4Values[q&7] * scale
		if q&8 != 0 {
			y[j] = -y[j]
		}
	}
	return y
}

func TestRepackMXFP4(t *testing.T) {
	// os numeros 0..15 e 15..0 em fila, o primeiro nos 4 bits de baixo
	in := make([]byte, 16)
	at := func(i int) byte {
		if i < 16 {
			return byte(i)
		}
		return byte(31 - i)
	}
	for i := range in {
		in[i] = at(2*i) | at(2*i+1)<<4
	}
	out := make([]byte, 16)
	repackMXFP4(in, out)
	for j, b := range out {
		if b&15 != at(j) || b>>4 != at(j+16) {
			t.Fatalf("byte %d = %02x", j, b)
		}
	}
}

// Pesos que sairam de um MXFP4 voltam sem perder nada; os outros erram pouco.
func TestQuantMXFP4(t *testing.T) {
	rng := rand.New(rand.NewSource(1))
	b, back := make([]byte, 17), make([]byte, 17)
	for i := 0; i < 3000; i++ {
		rng.Read(b)
		b[0] = byte(90 + rng.Intn(60))
		if i%3 == 0 { // so numeros pequenos: o expoente pode mudar, o valor nao
			for j := 1; j < 17; j++ {
				b[j] &= 0x99 | byte(rng.Intn(2))<<1
			}
		}
		x := dequantMXFP4(b)
		quantMXFP4(x, back)
		for j, v := range dequantMXFP4(back) {
			if v != x[j] {
				t.Fatalf("bloco %d: %v virou %v", i, x[j], v)
			}
		}
	}
	x := make([]float32, 32)
	for i := range x {
		x[i] = float32(rng.NormFloat64()) * 0.02
	}
	quantMXFP4(x, back)
	if e := rmsErr(x, dequantMXFP4(back)); e > 0.004 {
		t.Fatalf("erro %v", e)
	}
	quantMXFP4(make([]float32, 32), back)
	if !bytes.Equal(back, make([]byte, 17)) {
		t.Fatalf("zero virou %x", back)
	}
}

type fakeTensor struct {
	dtype string
	shape []int
	data  []byte
}

func f32bytes(x []float32) []byte {
	var b bytes.Buffer
	writeF32(&b, x)
	return b.Bytes()
}

func writeSTData(t *testing.T, path string, ts map[string]fakeTensor) {
	hdr, body := map[string]any{}, []byte{}
	for n, x := range ts {
		hdr[n] = map[string]any{"dtype": x.dtype, "shape": x.shape, "data_offsets": []int{len(body), len(body) + len(x.data)}}
		body = append(body, x.data...)
	}
	h, _ := json.Marshal(hdr)
	b := binary.LittleEndian.AppendUint64(nil, uint64(len(h)))
	if err := os.WriteFile(path, append(append(b, h...), body...), 0o644); err != nil {
		t.Fatal(err)
	}
}

const ossHidden, ossFF, ossExperts, ossVocab = 64, 32, 4, 16

// ossModel escreve um GPT-OSS minusculo. blocks: especialistas em MXFP4, como
// no original; senao, pesos soltos com os mesmos valores, como nas IAs ajustadas.
func ossModel(t *testing.T, blocks bool, rope, suffix string) string {
	dir := t.TempDir()
	os.WriteFile(filepath.Join(dir, "config.json"), []byte(`{"architectures":["GptOssForCausalLM"],"model_type":"gpt_oss",
	"hidden_size":64,"num_hidden_layers":1,"num_attention_heads":2,"num_key_value_heads":1,"head_dim":32,
	"intermediate_size":32,"vocab_size":16,"max_position_embeddings":1024,"rms_norm_eps":1e-5,"num_local_experts":4,
	"num_experts_per_tok":2,"sliding_window":128,"eos_token_id":6,`+rope+`}`), 0o644)
	os.WriteFile(filepath.Join(dir, "tokenizer.json"), []byte(`{"model":{"type":"BPE","vocab":{"a":0,"b":1,"c":2,"ab":3,"Ġ":4},"merges":["a b"]},
	"added_tokens":[{"id":5,"content":"<|startoftext|>","special":true},{"id":6,"content":"<|return|>","special":true}],
	"pre_tokenizer":{"type":"ByteLevel"}}`), 0o644)
	rng := rand.New(rand.NewSource(7))
	rnd := func(shape ...int) fakeTensor {
		n := 1
		for _, d := range shape {
			n *= d
		}
		x := make([]float32, n)
		for i := range x {
			x[i] = float32(rng.NormFloat64()) * 0.1
		}
		return fakeTensor{"F32", shape, f32bytes(x)}
	}
	p := "model.layers.0."
	ts := map[string]fakeTensor{
		"model.embed_tokens.weight": rnd(ossVocab, ossHidden), "lm_head.weight": rnd(ossVocab, ossHidden), "model.norm.weight": rnd(ossHidden),
		p + "input_layernorm.weight": rnd(ossHidden), p + "post_attention_layernorm.weight": rnd(ossHidden),
		p + "self_attn.q_proj.weight": rnd(64, ossHidden), p + "self_attn.q_proj.bias": rnd(64),
		p + "self_attn.k_proj.weight": rnd(32, ossHidden), p + "self_attn.k_proj.bias": rnd(32),
		p + "self_attn.v_proj.weight": rnd(32, ossHidden), p + "self_attn.v_proj.bias": rnd(32),
		p + "self_attn.o_proj.weight": rnd(ossHidden, 64), p + "self_attn.o_proj.bias": rnd(ossHidden),
		p + "self_attn.sinks": rnd(2), p + "mlp.router.weight": rnd(ossExperts, ossHidden), p + "mlp.router.bias": rnd(ossExperts),
		p + "mlp.experts.gate_up_proj_bias": rnd(ossExperts, 2*ossFF), p + "mlp.experts.down_proj_bias": rnd(ossExperts, ossHidden),
	}
	for _, m := range []struct {
		name     string
		rows, in int
	}{{"gate_up_proj", 2 * ossFF, ossHidden}, {"down_proj", ossHidden, ossFF}} {
		nb := m.in / 32
		q, e := make([]byte, ossExperts*m.rows*nb*16), make([]byte, ossExperts*m.rows*nb)
		rng.Read(q)
		for i := range e {
			e[i] = byte(118 + rng.Intn(4))
		}
		name := p + "mlp.experts." + m.name
		if blocks {
			ts[name+suffix+"_blocks"] = fakeTensor{"U8", []int{ossExperts, m.rows, nb, 16}, q}
			ts[name+suffix+"_scales"] = fakeTensor{"U8", []int{ossExperts, m.rows, nb}, e}
			continue
		}
		x := make([]float32, ossExperts*m.rows*m.in)
		for ex := 0; ex < ossExperts; ex++ {
			for r := 0; r < m.rows; r++ {
				for b := 0; b < nb; b++ {
					i := (ex*m.rows+r)*nb + b
					blk := append([]byte{e[i]}, make([]byte, 16)...)
					repackMXFP4(q[i*16:i*16+16], blk[1:])
					for j, v := range dequantMXFP4(blk) {
						x[(ex*m.in+b*32+j)*m.rows+r] = v
					}
				}
			}
		}
		ts[name] = fakeTensor{"F32", []int{ossExperts, m.in, m.rows}, f32bytes(x)}
	}
	writeSTData(t, filepath.Join(dir, "model.safetensors"), ts)
	return dir
}

const yarn = `"rope_theta":150000,"rope_scaling":{"rope_type":"yarn","factor":32.0,"beta_fast":32.0,"beta_slow":1.0,"original_max_position_embeddings":4096,"truncate":false}`

func convertOSS(t *testing.T, dir, typ string) *gguf.File {
	t.Helper()
	out := filepath.Join(t.TempDir(), "o.gguf")
	if err := Convert(Options{Dir: dir, Out: out, Type: typ}); err != nil {
		t.Fatal(err)
	}
	g, err := gguf.Open(out)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { g.Close() })
	return g
}

func values(x *gguf.Tensor) (y []float32) {
	for i := 0; i < len(x.Data); i += 17 {
		y = append(y, dequantMXFP4(x.Data[i:i+17])...)
	}
	return y
}

func TestConvertGptOss(t *testing.T) {
	dir := ossModel(t, true, yarn, "")
	g := convertOSS(t, dir, "q4_0")
	for k, want := range map[string]int64{"expert_count": 4, "expert_used_count": 2, "expert_feed_forward_length": 32,
		"attention.sliding_window": 128, "rope.scaling.original_context_length": 4096} {
		if v := g.Int("gpt-oss."+k, 0); v != want {
			t.Errorf("%s = %d, queria %d", k, v, want)
		}
	}
	if g.String("gpt-oss.rope.scaling.type") != "yarn" || g.String("tokenizer.ggml.pre") != "gpt-4o" || g.Int("general.file_type", 0) != 38 {
		t.Errorf("metadados: %v", g.Meta["general.file_type"])
	}
	for name, want := range map[string]gguf.GGMLType{
		"token_embd.weight": gguf.TypeQ8_0, "output.weight": gguf.TypeQ8_0, "blk.0.attn_q.weight": gguf.TypeQ8_0,
		"blk.0.attn_output.bias": gguf.TypeF32, "blk.0.attn_sinks.weight": gguf.TypeF32, "blk.0.post_attention_norm.weight": gguf.TypeF32,
		"blk.0.ffn_gate_inp.weight": gguf.TypeF32, "blk.0.ffn_gate_inp.bias": gguf.TypeF32, "blk.0.ffn_gate_exps.weight": gguf.TypeMXFP4,
		"blk.0.ffn_up_exps.weight": gguf.TypeMXFP4, "blk.0.ffn_down_exps.weight": gguf.TypeMXFP4, "blk.0.ffn_up_exps.bias": gguf.TypeF32,
	} {
		if x := g.Tensors[name]; x == nil || x.Type != want {
			t.Errorf("%s: %+v, queria %s", name, x, want)
		}
	}
	if len(g.Tensors) != 22 {
		t.Errorf("%d tensores", len(g.Tensors))
	}
	if d := g.Tensors["blk.0.ffn_gate_exps.weight"].Dims; len(d) != 3 || d[0] != ossHidden || d[1] != ossFF || d[2] != ossExperts {
		t.Errorf("dims %v", d)
	}

	// a mesma IA com os pesos soltos tem que dar os mesmos valores, nas mesmas posicoes
	loose := convertOSS(t, ossModel(t, false, yarn, ""), "q4_0")
	odd := convertOSS(t, ossModel(t, true, yarn, "_blocks"), "q4_0") // nomes com o sufixo repetido
	for _, n := range []string{"gate", "up", "down"} {
		n = "blk.0.ffn_" + n + "_exps.weight"
		a, b := values(g.Tensors[n]), values(loose.Tensors[n])
		if len(a) != ossExperts*ossFF*ossHidden || len(a) != len(b) {
			t.Fatalf("%s: %d e %d valores", n, len(a), len(b))
		}
		for i := range a {
			if a[i] != b[i] {
				t.Fatalf("%s[%d]: %v e %v", n, i, a[i], b[i])
			}
		}
		if !bytes.Equal(g.Tensors[n].Data, odd.Tensors[n].Data) {
			t.Errorf("%s mudou com o sufixo repetido", n)
		}
	}
	if x := convertOSS(t, ossModel(t, false, yarn, ""), "f16").Tensors["blk.0.ffn_up_exps.weight"]; x.Type != gguf.TypeF16 {
		t.Errorf("f16 virou %s", x.Type)
	}
}

// O transformers 5 grava o YaRN em rope_parameters.
func TestGptOssRopeParameters(t *testing.T) {
	r := strings.Replace(yarn, `"rope_theta":150000,"rope_scaling":{`, `"rope_parameters":{"rope_theta":150000,`, 1)
	g := convertOSS(t, ossModel(t, true, r, ""), "q8_0")
	if g.String("gpt-oss.rope.scaling.type") != "yarn" || g.Meta["gpt-oss.rope.freq_base"] != float32(150000) {
		t.Errorf("rope: %v", g.Meta["gpt-oss.rope.freq_base"])
	}
}
