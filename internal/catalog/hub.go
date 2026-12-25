package catalog

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/url"
	"sort"
	"strings"
	"time"
)

// HubURL e o endereco do Hugging Face.
var HubURL = "https://huggingface.co"

// HubRepo e um repositorio com arquivos GGUF.
type HubRepo struct {
	Repo      string `json:"repo"`
	Downloads int64  `json:"downloads"`
}

// HubFile e um arquivo de um repositorio.
type HubFile struct {
	Name  string  `json:"arquivo"`
	Size  int64   `json:"-"`
	GB    float64 `json:"gb"`
	RAM   int     `json:"ram_min_gb"`
	Cabe  int     `json:"cabe"`
	Visao bool    `json:"-"`
}

func hubGet(ctx context.Context, path string, v any) error {
	ctx, cancel := context.WithTimeout(ctx, 20*time.Second)
	defer cancel()
	req, err := http.NewRequestWithContext(ctx, "GET", HubURL+path, nil)
	if err != nil {
		return err
	}
	req.Header.Set("User-Agent", "open-llms")
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		return fmt.Errorf("nao consegui falar com o Hugging Face: %w", err)
	}
	defer resp.Body.Close()
	switch resp.StatusCode {
	case 200:
		return json.NewDecoder(resp.Body).Decode(v)
	case 401, 403, 404:
		return errors.New("esse repositorio nao existe, ou pede login no Hugging Face")
	}
	return fmt.Errorf("o Hugging Face respondeu %s", resp.Status)
}

// SearchHub procura repositorios com GGUF, os mais baixados primeiro.
func SearchHub(ctx context.Context, q string) ([]HubRepo, error) {
	var list []struct {
		ID        string `json:"id"`
		Downloads int64  `json:"downloads"`
		Gated     any    `json:"gated"`
	}
	v := url.Values{"search": {q}, "filter": {"gguf"}, "sort": {"downloads"}, "limit": {"15"}, "expand[]": {"downloads", "gated"}}
	if err := hubGet(ctx, "/api/models?"+v.Encode(), &list); err != nil {
		return nil, err
	}
	out := []HubRepo{}
	for _, x := range list {
		if x.Gated != nil && x.Gated != false {
			continue // so com login
		}
		out = append(out, HubRepo{x.ID, x.Downloads})
	}
	return out, nil
}

// HubFiles lista as IAs de um repositorio, da menor para a maior, e o arquivo
// de visao delas (vazio se nao veem imagens).
func HubFiles(ctx context.Context, repo string, ramGB float64) (models []HubFile, vision HubFile, err error) {
	if !ValidRepo(repo) {
		return nil, vision, fmt.Errorf("%q nao e um repositorio do Hugging Face (dono/nome)", repo)
	}
	var tree []struct {
		Type string `json:"type"`
		Path string `json:"path"`
		Size int64  `json:"size"`
	}
	if err := hubGet(ctx, "/api/models/"+repo+"/tree/main?recursive=true", &tree); err != nil {
		return nil, vision, err
	}
	models = []HubFile{}
	best := -1
	for _, f := range tree {
		if f.Type != "file" || !strings.HasSuffix(strings.ToLower(f.Path), ".gguf") {
			continue
		}
		h := HubFile{Name: f.Path, Size: f.Size, GB: gb(f.Size)}
		if IsVisionFile(f.Path) {
			if r := visionRank(f.Path); r > best {
				best, vision = r, h
			}
			continue
		}
		if Usable(f.Path) {
			m := Model{SizeGB: h.GB}
			h.RAM, h.Cabe = m.MinRAM(), m.Fit(ramGB)
			models = append(models, h)
		}
	}
	sort.SliceStable(models, func(a, b int) bool { return models[a].Size < models[b].Size })
	return models, vision, nil
}

// visionRank prefere o mmproj comprimido, depois o F16.
func visionRank(name string) int {
	n := strings.ToLower(name)
	switch {
	case strings.Contains(n, "q8"):
		return 3
	case strings.Contains(n, "bf16"): // nem todo processador faz rapido
		return 1
	case strings.Contains(n, "f16"):
		return 2
	}
	return 0
}
