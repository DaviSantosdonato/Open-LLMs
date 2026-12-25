// Package speech prepara um texto para ser lido em voz alta.
package speech

import (
	_ "embed"
	"regexp"
	"strings"
	"unicode"
	"unicode/utf8"
)

// As vozes sao gravacoes doadas em dominio publico (CC0) ao Unmute Voice
// Donation Project, por pessoas que autorizaram o uso para isto.
//
//go:embed vozes/feminina.mp3
var feminine []byte

//go:embed vozes/masculina.mp3
var masculine []byte

// Voice devolve a gravacao que serve de modelo. Aceita tambem os nomes das
// vozes da OpenAI, para os programas feitos para ela funcionarem.
func Voice(name string) ([]byte, bool) {
	switch strings.ToLower(name) {
	case "", "feminina", "alloy", "nova", "shimmer", "coral", "sage", "marin":
		return feminine, true
	case "masculina", "echo", "onyx", "fable", "ash", "ballad", "verse", "cedar":
		return masculine, true
	}
	return nil, false
}

var (
	reFence  = regexp.MustCompile("(?s)```.*?(```|$)")
	reThink  = regexp.MustCompile(`(?s)<think>.*?(</think>|$)`)
	reLink   = regexp.MustCompile(`!?\[([^\]]*)\]\([^)]*\)`)
	reURL    = regexp.MustCompile(`https?://\S+`)
	reRule   = regexp.MustCompile(`(?m)^\s*(?:[-*_]\s*){3,}$|^\s*\|?[\s:|-]*-{3}[\s:|-]*\|?\s*$`)
	reBullet = regexp.MustCompile(`(?m)^\s*(?:[-*+•]|#{1,6}|>)\s+`)
	reBox    = regexp.MustCompile(`(?m)^\s*\[[ xX]\]\s+`)
	reMark   = regexp.MustCompile("[*`~]+|\\b_+|_+\\b")
	reSpace  = regexp.MustCompile(`[ \t]+`)
)

// Clean tira o que nao se le em voz alta: codigo, enderecos, marcas do
// Markdown e emojis. E escreve os numeros por extenso.
func Clean(s string) string {
	s = reThink.ReplaceAllString(s, "")
	s = reFence.ReplaceAllString(s, "\n")
	s = reLink.ReplaceAllString(s, "$1")
	s = reURL.ReplaceAllString(s, "")
	s = reRule.ReplaceAllString(s, "")
	s = reBullet.ReplaceAllString(s, "")
	s = reBox.ReplaceAllString(s, "")
	s = reMark.ReplaceAllString(s, "")
	s = spell(s)
	s = strings.NewReplacer("|", ", ", "&", " e ", "=", " igual a ", "“", "", "”", "", "\"", "", "…", ".", "(", ", ", ")", ", ", "—", ", ", "–", ", ").Replace(s)
	s = strings.Map(func(r rune) rune {
		if r == '\n' || unicode.IsLetter(r) || unicode.IsSpace(r) || strings.ContainsRune(".,;:!?'-/+", r) || unicode.IsDigit(r) || unicode.Is(unicode.Mn, r) && r < 0x370 {
			return r
		}
		return -1
	}, s)
	s = regexp.MustCompile(`[ \t]*,(?:[ \t]*,)*`).ReplaceAllString(s, ",")
	s = regexp.MustCompile(`,[ \t]*([.!?;:\n]|$)`).ReplaceAllString(s, "$1")
	s = regexp.MustCompile(`(?m)^[\s,]+`).ReplaceAllString(s, "")
	return strings.TrimSpace(reSpace.ReplaceAllString(s, " "))
}

const (
	minPart = 40  // sozinha, uma frase menor que isto sai truncada
	maxPart = 220 // mais que isto, a IA se perde
)

// Split separa o texto limpo em pedacos para falar, sem cortar frases.
func Split(s string) []string {
	var parts []string
	cur := ""
	add := func(f string) {
		if f = strings.TrimSpace(f); f == "" {
			return
		}
		n := utf8.RuneCountInString(cur)
		if cur != "" && n >= minPart || n+utf8.RuneCountInString(f) > maxPart && cur != "" {
			parts = append(parts, cur)
			cur = ""
		}
		cur = strings.TrimSpace(cur + " " + f)
	}
	for _, line := range strings.Split(s, "\n") {
		if line = strings.TrimSpace(line); line == "" {
			continue
		}
		if r, _ := utf8.DecodeLastRuneInString(line); unicode.IsLetter(r) || unicode.IsDigit(r) || r == ',' {
			line = strings.TrimSuffix(line, ",") + "."
		}
		for _, f := range sentences(line) {
			for utf8.RuneCountInString(f) > maxPart {
				i := cut(f)
				add(f[:i])
				f = f[i:]
			}
			add(f)
		}
	}
	if cur != "" {
		if n := len(parts); n > 0 && utf8.RuneCountInString(cur) < minPart && utf8.RuneCountInString(parts[n-1]+cur) < maxPart {
			parts[n-1] += " " + cur
		} else {
			parts = append(parts, cur)
		}
	}
	return parts
}

func sentences(s string) []string {
	var out []string
	from := 0
	for i := 0; i < len(s)-1; i++ {
		if strings.ContainsRune(".!?;:", rune(s[i])) && s[i+1] == ' ' {
			out = append(out, s[from:i+1])
			from = i + 1
		}
	}
	return append(out, s[from:])
}

// cut acha onde partir uma frase comprida: numa virgula, senao num espaco.
func cut(f string) int {
	end := len(string([]rune(f)[:maxPart]))
	if i := strings.LastIndex(f[:end], ", "); i > end/3 {
		return i + 1
	}
	if i := strings.LastIndexByte(f[:end], ' '); i > 0 {
		return i
	}
	return end
}
