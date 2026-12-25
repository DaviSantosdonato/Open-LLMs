package catalog

import (
	"encoding/base64"
	"encoding/json"
	"fmt"
	"net/url"
	"os/exec"
	"strings"
)

// GitLabRepo e onde fica catalogo.json.
var GitLabRepo = "openworld-lab-group/Open-LLMs"

// EditURL e a pagina para editar a lista pelo navegador.
var EditURL = "https://gitlab.com/" + GitLabRepo + "/-/edit/main/catalogo.json"

// AddToGitLab acrescenta (ou troca, se o id ja existe) uma IA em catalogo.json
// direto no GitLab, usando o glab de quem tem permissao no projeto.
func AddToGitLab(e Entry) error {
	if _, err := exec.LookPath("glab"); err != nil {
		return fmt.Errorf("o glab (GitLab CLI) nao esta instalado")
	}
	api := "projects/" + url.PathEscape(GitLabRepo) + "/repository/files/catalogo.json"
	out, err := exec.Command("glab", "api", "--hostname", "gitlab.com", api+"?ref=main").Output()
	if err != nil {
		return fmt.Errorf("ler a lista: %w", err)
	}
	var cur struct {
		Last    string `json:"last_commit_id"`
		Content string `json:"content"`
	}
	if err := json.Unmarshal(out, &cur); err != nil {
		return err
	}
	raw, err := base64.StdEncoding.DecodeString(cur.Content)
	if err != nil {
		return err
	}
	b, err := addEntry(raw, e)
	if err != nil {
		return err
	}
	body, _ := json.Marshal(map[string]string{
		"branch":         "main",
		"commit_message": "Catalogo: " + e.Label,
		"content":        base64.StdEncoding.EncodeToString(b),
		"encoding":       "base64",
		"last_commit_id": cur.Last, // recusa se alguem mudou a lista no meio
	})
	cmd := exec.Command("glab", "api", "--hostname", "gitlab.com", "--method", "PUT", api,
		"--header", "Content-Type: application/json", "--input", "-")
	cmd.Stdin = strings.NewReader(string(body))
	if msg, err := cmd.CombinedOutput(); err != nil {
		return fmt.Errorf("gravar a lista: %s", strings.TrimSpace(string(msg)))
	}
	return nil
}

// addEntry poe e em catalogo.json, trocando a linha de mesmo id.
func addEntry(raw []byte, e Entry) ([]byte, error) {
	var c Catalog
	if len(strings.TrimSpace(string(raw))) > 0 {
		if err := json.Unmarshal(raw, &c); err != nil {
			return nil, fmt.Errorf("catalogo.json invalido: %w", err)
		}
	}
	found := false
	for i := range c.Models {
		if c.Models[i].ID == e.ID {
			c.Models[i], found = e, true
		}
	}
	if !found {
		c.Models = append(c.Models, e)
	}
	b, err := json.MarshalIndent(c, "", "  ")
	return append(b, '\n'), err
}
