// Package docs le os documentos da pessoa (PDF, Word, Excel, texto...),
// corta em trechos e acha os que respondem uma pergunta. Tudo fica no PC
// dela, em ~/.open-llms/documentos.
package docs

import (
	"archive/zip"
	"bytes"
	"encoding/xml"
	"errors"
	"fmt"
	"io"
	"os"
	"path"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"
	"unicode/utf16"
	"unicode/utf8"

	"github.com/klippa-app/go-pdfium"
	"github.com/klippa-app/go-pdfium/requests"
	"github.com/klippa-app/go-pdfium/webassembly"
	"golang.org/x/net/html"
)

// Page e um pedaco do documento com lugar proprio: pagina, slide ou planilha.
type Page struct {
	Where string // "página 3"; vazio quando o formato nao tem paginas
	Text  string
}

const (
	maxFile = 200 << 20 // um arquivo maior que isso nao e um documento
	maxText = 20 << 20  // texto de um pedaco so, ja aberto (contra zip-bomba)
)

// textos que qualquer editor abre
var plain = []string{".txt", ".md", ".csv", ".tsv", ".json", ".yaml", ".yml", ".toml", ".ini", ".log", ".xml", ".srt", ".vtt", ".tex", ".rst",
	".py", ".js", ".ts", ".tsx", ".jsx", ".go", ".rs", ".java", ".kt", ".c", ".h", ".cpp", ".hpp", ".cs", ".php", ".rb", ".swift", ".lua", ".luau", ".sql", ".sh", ".ps1", ".bat", ".css"}

// Knows diz se o arquivo e de um tipo que da para ler.
func Knows(p string) bool {
	e := strings.ToLower(filepath.Ext(p))
	switch e {
	case ".pdf", ".docx", ".odt", ".pptx", ".odp", ".xlsx", ".ods", ".epub", ".html", ".htm":
		return true
	}
	return slices.Contains(plain, e)
}

// Read tira o texto de um arquivo.
func Read(p string) ([]Page, error) {
	st, err := os.Stat(p)
	if err != nil {
		return nil, fmt.Errorf("não achei o arquivo %s", p)
	}
	if st.IsDir() {
		return nil, errors.New("isto é uma pasta")
	}
	if !Knows(p) {
		if e := strings.ToLower(filepath.Ext(p)); e == ".doc" || e == ".xls" || e == ".ppt" {
			return nil, fmt.Errorf("%s é o formato antigo do Office: abra e salve como %sx", e, e)
		}
		return nil, fmt.Errorf("ainda não sei ler arquivos %s", filepath.Ext(p))
	}
	if st.Size() > maxFile {
		return nil, fmt.Errorf("o arquivo passa de %d MB", maxFile>>20)
	}
	b, err := os.ReadFile(p)
	if err != nil {
		return nil, err
	}
	var pages []Page
	switch strings.ToLower(filepath.Ext(p)) {
	case ".pdf":
		pages, err = readPDF(b)
	case ".docx":
		pages, err = readZip(b, func(n string) bool { return n == "word/document.xml" }, "", docxRules)
	case ".odt", ".odp", ".ods":
		pages, err = readZip(b, func(n string) bool { return n == "content.xml" }, "", odtRules)
	case ".pptx":
		pages, err = readZip(b, func(n string) bool { ok, _ := path.Match("ppt/slides/slide*.xml", n); return ok }, "slide", pptRules)
	case ".xlsx":
		pages, err = readXLSX(b)
	case ".epub":
		pages, err = readEPUB(b)
	case ".html", ".htm":
		pages = []Page{{Text: htmlText(decode(b))}}
	default:
		pages = []Page{{Text: decode(b)}}
	}
	if err != nil {
		return nil, err
	}
	out := pages[:0]
	for _, pg := range pages {
		if pg.Text = tidy(pg.Text); pg.Text != "" {
			out = append(out, pg)
		}
	}
	if len(out) == 0 {
		if strings.EqualFold(filepath.Ext(p), ".pdf") {
			return nil, errors.New("este PDF não tem texto, só imagens (parece escaneado)")
		}
		return nil, errors.New("o arquivo não tem texto")
	}
	return out, nil
}

// decode entende UTF-8, UTF-16 (o Bloco de Notas antigo) e Windows-1252.
func decode(b []byte) string {
	if len(b) >= 2 && (b[0] == 0xFF && b[1] == 0xFE || b[0] == 0xFE && b[1] == 0xFF) {
		le := b[0] == 0xFF
		u := make([]uint16, 0, len(b)/2)
		for i := 2; i+1 < len(b); i += 2 {
			if le {
				u = append(u, uint16(b[i])|uint16(b[i+1])<<8)
			} else {
				u = append(u, uint16(b[i+1])|uint16(b[i])<<8)
			}
		}
		return string(utf16.Decode(u))
	}
	b = bytes.TrimPrefix(b, []byte("\xef\xbb\xbf"))
	if utf8.Valid(b) {
		return string(b)
	}
	const c1 = "€\u0081‚ƒ„…†‡ˆ‰Š‹Œ\u008dŽ\u008f\u0090‘’“”•–—˜™š›œ\u009džŸ"
	high := []rune(c1)
	var sb strings.Builder
	for _, c := range b {
		if c >= 0x80 && c < 0xA0 {
			sb.WriteRune(high[c-0x80])
		} else {
			sb.WriteRune(rune(c))
		}
	}
	return sb.String()
}

var (
	spaces = regexp.MustCompile(`[ \t\x{00A0}]+`)
	lines  = regexp.MustCompile(`\n{3,}`)
)

func tidy(s string) string {
	s = strings.NewReplacer("\r\n", "\n", "\r", "\n", "\x00", "", "\u00ad", "", "\ufffe", "").Replace(s)
	s = spaces.ReplaceAllString(s, " ")
	s = strings.ReplaceAll(s, "\n ", "\n")
	s = strings.ReplaceAll(s, " \n", "\n")
	return strings.TrimSpace(lines.ReplaceAllString(s, "\n\n"))
}

// ---------- PDF ----------

var pdfOnce = sync.OnceValues(func() (pdfium.Pool, error) {
	return webassembly.Init(webassembly.Config{MinIdle: 0, MaxIdle: 1, MaxTotal: 1})
})

func readPDF(b []byte) ([]Page, error) {
	pool, err := pdfOnce()
	if err != nil {
		return nil, err
	}
	in, err := pool.GetInstance(time.Minute)
	if err != nil {
		return nil, err
	}
	defer in.Close()
	doc, err := in.OpenDocument(&requests.OpenDocument{File: &b})
	if err != nil {
		if strings.Contains(strings.ToLower(err.Error()), "password") {
			return nil, errors.New("este PDF tem senha")
		}
		return nil, errors.New("não consegui abrir este PDF (está estragado?)")
	}
	defer in.FPDF_CloseDocument(&requests.FPDF_CloseDocument{Document: doc.Document})
	n, err := in.FPDF_GetPageCount(&requests.FPDF_GetPageCount{Document: doc.Document})
	if err != nil {
		return nil, err
	}
	var out []Page
	for i := range n.PageCount {
		r, err := in.GetPageText(&requests.GetPageText{Page: requests.Page{ByIndex: &requests.PageByIndex{Document: doc.Document, Index: i}}})
		if err != nil {
			continue // uma pagina ruim nao perde o resto
		}
		out = append(out, Page{fmt.Sprintf("página %d", i+1), r.Text})
	}
	return out, nil
}

// ---------- Office, LibreOffice e EPUB: XML dentro de um zip ----------

// rules diz o que cada marca do XML vira: text sao as que tem texto dentro
// (vazio: todas), e after o que vai depois que a marca fecha.
type rules struct {
	text  string
	after map[string]string
}

var (
	docxRules = rules{"t", map[string]string{"p": "\n", "tab": "\t", "br": "\n", "cr": "\n", "tc": " | ", "tr": "\n"}}
	pptRules  = rules{"t", map[string]string{"p": "\n", "br": "\n", "tc": " | ", "tr": "\n"}}
	odtRules  = rules{"", map[string]string{"p": "\n", "h": "\n", "tab": "\t", "s": " ", "line-break": "\n", "table-cell": " | ", "table-row": "\n"}}
)

func openZip(f *zip.File) ([]byte, error) {
	r, err := f.Open()
	if err != nil {
		return nil, err
	}
	defer r.Close()
	b, err := io.ReadAll(io.LimitReader(r, maxText+1))
	if err == nil && len(b) > maxText {
		err = errors.New("o arquivo tem texto demais")
	}
	return b, err
}

func newZip(b []byte) (*zip.Reader, error) {
	z, err := zip.NewReader(bytes.NewReader(b), int64(len(b)))
	if err != nil {
		return nil, errors.New("o arquivo está estragado ou tem senha")
	}
	return z, nil
}

var digits = regexp.MustCompile(`\d+`)

// byNumber deixa slide2 antes de slide10.
func byNumber(a, b *zip.File) int {
	x, _ := strconv.Atoi(digits.FindString(path.Base(a.Name)))
	y, _ := strconv.Atoi(digits.FindString(path.Base(b.Name)))
	return x - y
}

func readZip(b []byte, want func(string) bool, where string, ru rules) ([]Page, error) {
	z, err := newZip(b)
	if err != nil {
		return nil, err
	}
	var files []*zip.File
	for _, f := range z.File {
		if want(f.Name) {
			files = append(files, f)
		}
	}
	slices.SortFunc(files, byNumber)
	var out []Page
	for i, f := range files {
		x, err := openZip(f)
		if err != nil {
			return nil, err
		}
		pg := Page{Text: xmlText(x, ru)}
		if where != "" {
			pg.Where = fmt.Sprintf("%s %d", where, i+1)
		}
		out = append(out, pg)
	}
	return out, nil
}

func xmlText(b []byte, ru rules) string {
	var sb strings.Builder
	d := xml.NewDecoder(bytes.NewReader(b))
	in := ru.text == ""
	cell := 0
	for {
		t, err := d.Token()
		if err != nil {
			return sb.String()
		}
		switch t := t.(type) {
		case xml.StartElement:
			if ru.text != "" && t.Name.Local == ru.text {
				in = true
			}
			if t.Name.Local == "tc" || t.Name.Local == "table-cell" {
				cell++
			}
		case xml.EndElement:
			if ru.text != "" && t.Name.Local == ru.text {
				in = false
			}
			a := ru.after[t.Name.Local]
			if t.Name.Local == "tc" || t.Name.Local == "table-cell" {
				cell--
			} else if cell > 0 && a == "\n" {
				a = " " // a linha da tabela fica numa linha so
			}
			sb.WriteString(a)
		case xml.CharData:
			if in {
				sb.Write(t)
			}
		}
	}
}

// readXLSX poe cada linha da planilha numa linha, com as colunas em " | ".
func readXLSX(b []byte) ([]Page, error) {
	z, err := newZip(b)
	if err != nil {
		return nil, err
	}
	var shared []string
	names := []string{}
	var sheets []*zip.File
	for _, f := range z.File {
		ok, _ := path.Match("xl/worksheets/sheet*.xml", f.Name)
		switch {
		case ok:
			sheets = append(sheets, f)
		case f.Name == "xl/sharedStrings.xml":
			x, err := openZip(f)
			if err != nil {
				return nil, err
			}
			var s struct {
				SI []struct {
					T string `xml:"t"`
					R []struct {
						T string `xml:"t"`
					} `xml:"r"`
				} `xml:"si"`
			}
			if xml.Unmarshal(x, &s) != nil {
				return nil, errors.New("não consegui ler os textos da planilha")
			}
			for _, si := range s.SI {
				t := si.T
				for _, r := range si.R {
					t += r.T
				}
				shared = append(shared, t)
			}
		case f.Name == "xl/workbook.xml":
			x, err := openZip(f)
			if err != nil {
				return nil, err
			}
			var w struct {
				S []struct {
					Name string `xml:"name,attr"`
				} `xml:"sheets>sheet"`
			}
			xml.Unmarshal(x, &w)
			for _, s := range w.S {
				names = append(names, s.Name)
			}
		}
	}
	slices.SortFunc(sheets, byNumber)
	var out []Page
	for i, f := range sheets {
		x, err := openZip(f)
		if err != nil {
			return nil, err
		}
		var s struct {
			Rows []struct {
				C []struct {
					T  string `xml:"t,attr"`
					V  string `xml:"v"`
					IS string `xml:"is>t"`
				} `xml:"c"`
			} `xml:"sheetData>row"`
		}
		if xml.Unmarshal(x, &s) != nil {
			return nil, errors.New("não consegui ler a planilha")
		}
		var sb strings.Builder
		for _, r := range s.Rows {
			var cols []string
			for _, c := range r.C {
				v := c.V + c.IS
				if n, err := strconv.Atoi(c.V); c.T == "s" && err == nil && n >= 0 && n < len(shared) {
					v = shared[n]
				}
				cols = append(cols, v)
			}
			if l := strings.Trim(strings.Join(cols, " | "), " |"); l != "" {
				sb.WriteString(l + "\n")
			}
		}
		where := fmt.Sprintf("planilha %d", i+1)
		if len(names) == len(sheets) {
			where = "planilha " + names[i]
		}
		out = append(out, Page{where, sb.String()})
	}
	return out, nil
}

func readEPUB(b []byte) ([]Page, error) {
	z, err := newZip(b)
	if err != nil {
		return nil, err
	}
	var out []Page
	for _, f := range z.File {
		switch strings.ToLower(path.Ext(f.Name)) {
		case ".xhtml", ".html", ".htm":
			x, err := openZip(f)
			if err != nil {
				return nil, err
			}
			out = append(out, Page{Text: htmlText(decode(x))})
		}
	}
	return out, nil
}

func htmlText(s string) string {
	var sb strings.Builder
	t := html.NewTokenizer(strings.NewReader(s))
	skip := ""
	for {
		switch t.Next() {
		case html.ErrorToken:
			return sb.String()
		case html.TextToken:
			if skip == "" {
				sb.WriteString(strings.Join(strings.Fields(" "+string(t.Text())+" "), " ") + " ")
			}
		case html.StartTagToken, html.SelfClosingTagToken:
			n, _ := t.TagName()
			switch tag := string(n); tag {
			case "script", "style", "noscript":
				if skip == "" {
					skip = tag
				}
			case "br":
				sb.WriteString("\n")
			}
		case html.EndTagToken:
			n, _ := t.TagName()
			switch tag := string(n); tag {
			case skip:
				skip = ""
			case "p", "div", "li", "tr", "h1", "h2", "h3", "h4", "h5", "h6", "title", "table", "section", "blockquote", "pre":
				sb.WriteString("\n")
			case "td", "th":
				sb.WriteString("| ")
			}
		}
	}
}
