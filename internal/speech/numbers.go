package speech

import (
	"regexp"
	"strconv"
	"strings"
)

var (
	ones     = strings.Fields("zero um dois três quatro cinco seis sete oito nove dez onze doze treze quatorze quinze dezesseis dezessete dezoito dezenove")
	tens     = strings.Fields("- - vinte trinta quarenta cinquenta sessenta setenta oitenta noventa")
	hundreds = strings.Fields("- cento duzentos trezentos quatrocentos quinhentos seiscentos setecentos oitocentos novecentos")
	months   = strings.Fields("- janeiro fevereiro março abril maio junho julho agosto setembro outubro novembro dezembro")
)

// words escreve um numero por extenso. fem: "duas", "duzentas".
func words(n int64, fem bool) string {
	switch {
	case n < 0:
		return "menos " + words(-n, fem)
	case n < 20:
		if fem && n == 1 {
			return "uma"
		}
		if fem && n == 2 {
			return "duas"
		}
		return ones[n]
	case n < 100:
		return join(tens[n/10], n%10, fem)
	case n == 100:
		return "cem"
	case n < 1000:
		h := hundreds[n/100]
		if fem && n >= 200 {
			h = strings.TrimSuffix(h, "os") + "as"
		}
		return join(h, n%100, fem)
	case n < 1_000_000:
		head := "mil"
		if n >= 2000 {
			head = words(n/1000, fem) + " mil"
		}
		return group(head, n%1000, fem)
	case n < 1_000_000_000:
		return group(scale(n/1_000_000, "milhão", "milhões"), n%1_000_000, fem)
	case n < 1_000_000_000_000:
		return group(scale(n/1_000_000_000, "bilhão", "bilhões"), n%1_000_000_000, fem)
	}
	// grande demais para falar: um algarismo de cada vez
	return digits(strconv.FormatInt(n, 10))
}

func join(head string, rest int64, fem bool) string {
	if rest == 0 {
		return head
	}
	return head + " e " + words(rest, fem)
}

// group: "mil e cem", "mil e cinco", mas "mil duzentos e dez".
func group(head string, rest int64, fem bool) string {
	switch {
	case rest == 0:
		return head
	case rest < 100, rest < 1000 && rest%100 == 0:
		return head + " e " + words(rest, fem)
	}
	return head + " " + words(rest, fem)
}

func scale(n int64, one, many string) string {
	if n == 1 {
		return "um " + one
	}
	return words(n, false) + " " + many
}

func digits(s string) string {
	var out []string
	for _, c := range s {
		if c >= '0' && c <= '9' {
			out = append(out, ones[c-'0'])
		}
	}
	return strings.Join(out, " ")
}

const num = `\d{1,3}(?:\.\d{3})+(?:,\d+)?|\d+(?:,\d+)?`

var (
	reMoney = regexp.MustCompile(`(R\$|US\$|€)\s?(` + num + `)(?:\s(mil|milhão|milhões|bilhão|bilhões)\b)?`)
	reClock = regexp.MustCompile(`\b([01]?\d|2[0-4])(?:h([0-5]\d)?(?:min)?|:([0-5]\d))\b`)
	reDate  = regexp.MustCompile(`\b(0?[1-9]|[12]\d|3[01])/(0?[1-9]|1[0-2])(?:/(\d{4}))?\b`)
	reUnit  = regexp.MustCompile(`(` + num + `)\s?(%|°C|°|km/h|km|kg|cm|mm|ml|GB|MB|KB|TB|kWh|m²)(\W|$)`)
	reOrd   = regexp.MustCompile(`\b(\d{1,2})([ºª°])`)
	rePhone = regexp.MustCompile(`\(?\b\d{2}\)?\s?9?\d{4}-\d{4}\b`)
	reRange = regexp.MustCompile(`(\d)\s?[-–]\s?(\d)`)
	reNum   = regexp.MustCompile(`(^|[^\pL\d.,])(-?)(` + num + `)`)
	reFem   = regexp.MustCompile(`(?i)^\s(\pL+)`)

	unitNames = map[string][2]string{
		"%": {"por cento", "por cento"}, "°C": {"grau", "graus"}, "°": {"grau", "graus"},
		"km/h": {"quilômetro por hora", "quilômetros por hora"}, "km": {"quilômetro", "quilômetros"},
		"kg": {"quilo", "quilos"}, "cm": {"centímetro", "centímetros"}, "mm": {"milímetro", "milímetros"},
		"ml": {"mililitro", "mililitros"}, "GB": {"giga", "gigas"}, "MB": {"mega", "megas"},
		"KB": {"quilobyte", "quilobytes"}, "TB": {"tera", "teras"}, "kWh": {"quilowatt-hora", "quilowatts-hora"},
		"m²": {"metro quadrado", "metros quadrados"},
	}
	ordM = strings.Fields("- primeiro segundo terceiro quarto quinto sexto sétimo oitavo nono décimo")
)

// value le "1.200,50": a parte inteira e os algarismos depois da virgula.
func value(s string) (int64, string) {
	whole, frac, _ := strings.Cut(strings.ReplaceAll(s, ".", ""), ",")
	n, err := strconv.ParseInt(whole, 10, 64)
	if err != nil {
		return -1, whole
	}
	return n, frac
}

func number(s string, fem bool) string {
	n, frac := value(s)
	if n < 0 {
		return digits(s)
	}
	if len(s) > 1 && s[0] == '0' && !strings.Contains(s, ",") {
		return digits(s) // 007, um codigo
	}
	out := words(n, fem)
	if strings.Trim(frac, "0") != "" {
		out += " vírgula "
		for strings.HasPrefix(frac, "0") {
			out += "zero "
			frac = frac[1:]
		}
		f, err := strconv.ParseInt(frac, 10, 64)
		if err != nil || len(frac) > 3 {
			return out + digits(frac)
		}
		out += words(f, false)
	}
	return out
}

func money(coin, s, mult string) string {
	one, many := "real", "reais"
	switch coin {
	case "US$":
		one, many = "dólar", "dólares"
	case "€":
		one, many = "euro", "euros"
	}
	if mult != "" {
		if mult != "mil" {
			many = "de " + many
		}
		return number(s, false) + " " + mult + " " + many
	}
	n, frac := value(s)
	if n < 0 {
		return digits(s) + " " + many
	}
	if n >= 1_000_000 && n%1_000_000 == 0 {
		many = "de " + many
	}
	name := many
	if n == 1 {
		name = one
	}
	out := words(n, false) + " " + name
	c, _ := strconv.ParseInt((frac + "00")[:2], 10, 64)
	if c == 0 {
		return out
	}
	cents := words(c, false) + " centavos"
	if c == 1 {
		cents = "um centavo"
	}
	if n == 0 {
		return cents
	}
	return out + " e " + cents
}

func clock(h, m string) string {
	hn, _ := strconv.ParseInt(h, 10, 64)
	mn, _ := strconv.ParseInt(m, 10, 64)
	out := words(hn, true) + " horas"
	if hn <= 1 {
		out = words(hn, true) + " hora"
	}
	if mn == 0 {
		return out
	}
	return out + " e " + words(mn, false)
}

// spell troca os numeros do texto pelas palavras que uma pessoa diria.
func spell(s string) string {
	sub := func(re *regexp.Regexp, f func(m []string) string) {
		s = re.ReplaceAllStringFunc(s, func(x string) string { return f(re.FindStringSubmatch(x)) })
	}
	sub(reMoney, func(m []string) string { return money(m[1], m[2], m[3]) })
	sub(rePhone, func(m []string) string { return digits(m[0]) })
	sub(reDate, func(m []string) string {
		d, _ := strconv.ParseInt(m[1], 10, 64)
		mo, _ := strconv.Atoi(m[2])
		day := words(d, false)
		if d == 1 {
			day = "primeiro"
		}
		if m[3] == "" {
			return day + " de " + months[mo]
		}
		y, _ := strconv.ParseInt(m[3], 10, 64)
		return day + " de " + months[mo] + " de " + words(y, false)
	})
	sub(reClock, func(m []string) string { return clock(m[1], m[2]+m[3]) })
	sub(reUnit, func(m []string) string {
		u := unitNames[m[2]]
		name := u[1]
		if m[1] == "1" {
			name = u[0]
		}
		return number(m[1], false) + " " + name + m[3]
	})
	sub(reOrd, func(m []string) string {
		n, _ := strconv.Atoi(m[1])
		if n < 1 || n > 10 {
			return m[1]
		}
		o := ordM[n]
		if m[2] == "ª" {
			o = strings.TrimSuffix(o, "o") + "a"
		}
		return o
	})
	s = reRange.ReplaceAllString(s, "$1 a $2")
	var out strings.Builder
	last := 0
	for _, m := range reNum.FindAllStringSubmatchIndex(s, -1) {
		out.WriteString(s[last:m[3]])
		if m[4] != m[5] {
			out.WriteString("menos ")
		}
		// "duas pessoas", "duzentas casas": pela terminacao da palavra seguinte
		fem := false
		if w := reFem.FindStringSubmatch(s[m[7]:]); w != nil {
			l := strings.ToLower(w[1])
			fem = strings.HasSuffix(l, "as") || strings.HasSuffix(l, "ções") || strings.HasSuffix(l, "ades") || l == "vezes"
			for _, no := range []string{"dias", "programas", "problemas", "sistemas", "temas", "mapas"} {
				fem = fem && l != no
			}
		}
		out.WriteString(number(s[m[6]:m[7]], fem))
		last = m[7]
	}
	return out.String() + s[last:]
}
