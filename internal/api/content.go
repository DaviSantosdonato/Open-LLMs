package api

import (
	"encoding/json"
	"errors"
	"fmt"
	"strings"

	"github.com/OpenWorld-lab/Open-LLMs/internal/backend"
	"github.com/OpenWorld-lab/Open-LLMs/internal/catalog"
	"github.com/OpenWorld-lab/Open-LLMs/internal/picture"
)

const (
	maxBody   = 128 << 20 // o pedido inteiro, com as imagens da conversa em base64
	maxImages = 8         // por mensagem
)

// content le o conteudo de uma mensagem: um texto, ou partes de texto e
// imagem. O que o Open-LLMs nao entende vira erro, para a pessoa nunca achar
// que a IA viu (ou ouviu) algo que ela nao recebeu.
func content(role string, raw json.RawMessage) (backend.Msg, error) {
	msg := backend.Msg{Role: "user"}
	if role == "assistant" || role == "system" || role == "developer" {
		msg.Role = role
	}
	if len(raw) == 0 || json.Unmarshal(raw, &msg.Content) == nil { // texto, null ou nada
		return msg, nil
	}
	var parts []struct {
		Type  string          `json:"type"`
		Text  string          `json:"text"`
		Image json.RawMessage `json:"image_url"`
	}
	if json.Unmarshal(raw, &parts) != nil {
		return msg, errors.New("o conteudo da mensagem precisa ser um texto ou uma lista de partes")
	}
	var texts []string
	var list []backend.Part
	images := 0
	for _, p := range parts {
		switch {
		case p.Type == "image_url":
			if msg.Role != "user" {
				return msg, errors.New("imagens so podem vir nas mensagens do usuario")
			}
			if images++; images > maxImages {
				return msg, fmt.Errorf("sao no maximo %d imagens por mensagem", maxImages)
			}
			// o formato da OpenAI e {"url": "..."}; alguns apps mandam o texto direto
			var url string
			if json.Unmarshal(p.Image, &url) != nil {
				var o struct {
					URL string `json:"url"`
				}
				json.Unmarshal(p.Image, &o)
				url = o.URL
			}
			img, err := picture.FromDataURL(url)
			if err != nil {
				return msg, err
			}
			list = append(list, backend.Part{Image: img})
		case p.Type == "input_audio":
			return msg, errors.New("o Open-LLMs ainda nao aceita audio")
		case p.Text != "":
			texts = append(texts, p.Text)
			list = append(list, backend.Part{Text: p.Text})
		case p.Type == "" || p.Type == "text" || msg.Role == "assistant":
			// texto vazio, ou partes que a propria IA criou (recusa, raciocinio)
		default:
			return msg, fmt.Errorf("o Open-LLMs nao aceita partes do tipo %q; mande text ou image_url", p.Type)
		}
	}
	msg.Content = strings.Join(texts, "\n")
	if images > 0 {
		msg.Parts = list
	}
	return msg, nil
}

// seers lista as IAs do catalogo que veem imagens.
func seers() []string {
	var ids []string
	for _, m := range catalog.Models {
		if m.Sees() {
			ids = append(ids, m.ID)
		}
	}
	return ids
}
