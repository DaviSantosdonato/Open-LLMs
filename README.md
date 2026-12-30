<div align="center"><img src="docs/banner.png" alt="Open LLMs" width="100%"></div>

<div align="center"><img src="brand/logo.png" width="96" alt="Open-LLMs"></div>

<div align="center"><h1>Open-LLMs</h1></div>
<div align="center"><b>IAs no seu PC, só com o processador e a RAM.</b><br>Escolha no menu, baixe e converse. Sem placa de vídeo.</div>

---

<div align="center"><img src="docs/img/1-inicio.png" width="820" alt="Tela inicial do Open-LLMs"></div>

O Open-LLMs baixa modelos de IA e roda no seu computador. Cinco pontos fazem a diferença:

- **Feito para CPU.** Ele vê quanta RAM o seu PC tem e mostra, para cada IA, se ela cabe ou não.
- **Motor próprio.** Escrito do zero em Go e assembly, sem copiar o llama.cpp. Roda 14 das 16 IAs da lista: todos os Gemma 4 (12B, E4B e E2B), Qwen3, Llama, Phi-4 e os Nemotron da NVIDIA (incluindo a arquitetura híbrida Mamba + atenção do Nemotron 3 Nano). O Gemma 4 12B Q3 usa o [llama.cpp](https://github.com/ggml-org/llama.cpp), até o nosso motor ler a compressão Q3_K, e o Qwen3-VL 2B também, porque o nosso motor só lê texto.
- **IAs que veem imagens.** Mande uma foto ou um print e pergunte sobre ele, no app de janela ou pela API (veja [Imagens](#imagens)).
- **Conversor próprio.** Pega um modelo original do Hugging Face e converte para o Open-LLMs, sem ferramenta de fora. Assim dá para usar IAs que não estão na lista.
- **Sempre atualizado.** Você instala uma vez. Cada mudança no código vira uma versão nova, e o app se atualiza sozinho ao abrir.

## A interface

Rode `open-llms` sem nada e abre a interface no terminal. Na tela inicial, é só escrever: a IA escolhida é baixada (na primeira vez), carregada e já responde.

Na conversa, as mensagens ficam à esquerda e um painel à direita mostra a IA em uso, quanto da memória da conversa já foi usada, a velocidade e a máquina:

<div align="center"><img src="docs/img/2-conversa.png" width="820" alt="Conversa no Open-LLMs"></div>

O **Ctrl+P** abre o seletor de IA por cima da tela, com busca. Cada IA tem uma bolinha: verde se cabe na sua RAM, amarela se fica apertado, vermelha se não cabe. ✓ = já baixada.

<div align="center"><img src="docs/img/3-seletor.png" width="820" alt="Seletor de IA (Ctrl+P)"></div>

O **Ctrl+R** abre o histórico: toda conversa fica salva no seu PC (em `~/.open-llms/conversas`), com busca pelo texto. Enter reabre a conversa com a mesma IA e dá para continuar de onde parou; Ctrl+D apaga.

A **memória** vale entre conversas: escreva "lembra que…" (por exemplo, *lembra que meu nome é Davi e eu programo em Go*) e toda conversa nova, em qualquer IA, começa sabendo disso. O **Ctrl+L** mostra o que está guardado: dá para escrever um item novo e apertar Enter, ou apagar com Ctrl+D. A memória fica só no seu PC, em `~/.open-llms/memoria.txt`; cada pessoa (cada usuário do computador) tem a sua, junto com o seu histórico.

O **Ctrl+K** abre a lista de comandos:

<div align="center"><img src="docs/img/4-comandos.png" width="820" alt="Lista de comandos (Ctrl+K)"></div>

| Tecla | O que faz |
| --- | --- |
| `Enter` | enviar (se nenhuma IA estiver carregada, carrega e envia) |
| `Ctrl+P` | escolher a IA (digite para buscar) |
| `Ctrl+K` | lista de comandos |
| `Ctrl+J` | pular linha na mensagem |
| `Esc` | parar a resposta no meio |
| `Ctrl+N` | conversa nova |
| `Ctrl+R` | histórico de conversas (no histórico, `Ctrl+D` apaga) |
| `Ctrl+L` | memória: o que as IAs lembram de você entre conversas |
| `Ctrl+O` | abrir a interface web no navegador |
| `Ctrl+E` | IAs com "motor próprio": trocar entre o llama.cpp e o motor Open-LLMs |
| `Ctrl+D` | no seletor: apagar a IA do disco |
| `PgUp` `PgDn` | rolar a conversa |
| `Ctrl+C` | sair |

### Conversas longas

O tamanho da memória da conversa (o contexto) é calculado para cada IA e para a RAM do seu PC: quanto mais RAM sobra depois de carregar a IA, maior o contexto, até 32 mil tokens. Num PC de 16 GB, o Qwen3 4B conversa com 16 mil tokens no llama.cpp e com 32 mil no motor próprio; com pouca RAM, fica em 4 mil. O painel da direita mostra quanto já foi usado.

Quando a conversa enche, as mensagens mais antigas saem da memória da IA e as mais recentes continuam; o histórico salvo continua com tudo.

O Open-LLMs lembra a última IA usada. Enquanto uma IA está carregada pelo llama.cpp, ela também fica disponível como API compatível com a da OpenAI em `http://127.0.0.1:8080`.

## O app de janela

Além da interface no terminal, o Open-LLMs tem um app de janela para Windows, Mac e Linux. O instalador (logo abaixo, em [Instalar](#instalar)) já põe o app no Menu Iniciar e na área de trabalho do Windows e no menu de aplicativos do Linux. Pelo terminal, abra com:

```bash
open-llms app
```

Na primeira vez ele baixa o app (uma vez só, e confere o arquivo). O app sai em toda versão para Windows, Linux e Mac (chip Apple e Intel). O app liga o motor do Open-LLMs sozinho e desliga junto quando você fecha a janela; as IAs são as mesmas do terminal, na mesma pasta.

<div align="center"><img src="docs/img/5-app-inicio.png" width="820" alt="Tela inicial do app do Open-LLMs"></div>

O que dá para fazer nele:

- **Conversar com as IAs do catálogo.** A IA que ainda não foi baixada baixa sozinha na primeira mensagem, com a barra de andamento. Quem pensa antes de responder (como o DeepSeek-R1) mostra o raciocínio fechado, para abrir se quiser. As respostas aparecem formatadas: títulos, listas, tabelas, código e links.
- **Mandar imagens.** O botão **+** anexa PNG e JPG além de arquivos de texto, e a imagem aparece em miniatura na conversa. As IAs que servem para isso têm **vê imagens** na lista; se a escolhida só lê texto, o app avisa e não envia.
- **Anexar documentos e áudios.** O **+** (ou arrastar para a janela) também aceita PDF, Word, Excel e áudios, inclusive os do WhatsApp: o áudio vira texto na conversa. Na primeira vez que você anexa um áudio, baixa uma IA de 1 GB que ouve.
- **Criar imagens.** No menu de modo (Código, Perguntar…), escolha **Criar imagem** e descreva o que quer, em português. A IA da conversa passa o pedido para o inglês e a DreamShaper 8 LCM desenha em 512×512; para mudar algo, peça na mensagem seguinte. Num processador de 4 núcleos levou uns 40 segundos por imagem. Na primeira vez baixa 1,8 GB. Funciona no Windows e no Linux de 64 bits (Intel e AMD). Mãos, textos e cenas com muitos detalhes costumam sair errados.
- **Ouvir as respostas.** O botão de alto-falante, embaixo de cada resposta, lê o texto em voz alta em português. Pula códigos e lê valores, datas e horas por extenso. A voz (feminina ou masculina) se escolhe em Configurações → Aparência. Na primeira vez baixa uma IA de 220 MB.
- **Responder com base nos seus documentos.** Em Configurações → Documentos, adicione arquivos ou uma pasta. A IA consulta os trechos certos antes de responder e mostra de onde tirou (veja [Documentos](#documentos)).
- **Trazer outra IA.** Em Configurações → Motor do Open-LLMs, escolha um arquivo GGUF do seu PC ou procure uma IA no Hugging Face (veja [Trazer outra IA](#trazer-outra-ia)).
- **Um agente que trabalha numa pasta sua.** No modo Código ele cria e reescreve arquivos (só dentro da pasta de trabalho) e roda comandos (no PowerShell, no Windows); o app mostra cada passo e faz quando você aprova, ou sozinho no modo Automático. Ele só reescreve um arquivo seu depois de ler, e só pensa mais quando um passo dá errado ou se repete, para responder antes. Um comando que passa de 10 minutos é encerrado, e o botão de parar encerra na hora. Os modos Planejar, Perguntar e Depurar mudam o jeito de trabalhar.
- **Acesso à internet.** O agente pesquisa na web e abre páginas para ler; a página aberta também aparece no painel Navegador da sessão.
- **Painéis em cada sessão:** Terminal, Caderno (Python, guardando as variáveis entre células), Navegador e Arquivos (ler, editar e citar no chat com `@arquivo`).
- **Memória**, a mesma do terminal: o que as IAs lembram de você entre conversas, em Configurações → Motor do Open-LLMs. No app ela também **guarda sozinha o que for importante**: quando você conta algo sobre você (nome, trabalho, projetos, como prefere as respostas), a IA anota depois de responder. Só fica o que estava mesmo na sua mensagem, e dá para desligar no mesmo lugar.
- **Servidores MCP.** Ligue ferramentas de outros programas, rodando neste PC (ex.: `npx -y @modelcontextprotocol/server-filesystem C:/Projetos`) ou por um endereço na internet, em Configurações → Servidores MCP. Servidores na internet que pedem login com a sua conta mostram **Entrar com a sua conta**: o login abre no navegador, o app guarda neste PC o acesso que o servidor devolve e renova sozinho quando vence (dá para sair em **Sair da conta**). Servidores que usam uma chave fixa recebem a chave nos cabeçalhos. Funciona o formato http atual e o antigo (por eventos, endereços terminados em `/sse`). O agente vê as ferramentas e usa com a sua aprovação.
- **Skills.** Instruções prontas para certas tarefas: uma pasta com um `SKILL.md` (nome, descrição e os passos). O agente lê a skill certa quando a tarefa pede, ou você escreve `/nome-da-skill` no começo da mensagem. Valem as suas (Configurações → Skills) e as da pasta `.open-llms/skills` de cada projeto.
- **Plugins.** Pacotes que juntam skills e servidores MCP, instalados de um repositório Git ou de uma pasta (Configurações → Plugins). Formato logo abaixo.
- **Atualiza sozinho.** Cada mudança no código vira uma versão nova; o app confere ao abrir e a cada minuto, baixa e confere o SHA256. Se a versão nova chega logo ao abrir, antes de você mexer, ele já reabre nela; se chega com o app em uso, aparece **Reiniciar para atualizar** (e ela vale na próxima vez que abrir). Dá para desligar em Configurações → Sobre e licenças.

<div align="center"><img src="docs/img/6-app-agente.png" width="820" alt="O agente contando as linhas de um arquivo com um comando"></div>

<div align="center"><img src="docs/img/7-app-web.png" width="820" alt="O agente pesquisando na web"></div>

<div align="center"><img src="docs/img/8-app-mcp.png" width="820" alt="O agente usando uma ferramenta de um servidor MCP"></div>

<div align="center"><img src="docs/img/9-app-extensoes.png" width="820" alt="Servidores MCP nas configurações do app"></div>

### Treinar

A página **Treinar** (no menu lateral) tem dois modos:

- **Simples**: skills, integrações (servidores MCP) e documentos num lugar só.
- **Complexo**, nas IAs do motor próprio:
  - **Treinar com uma IA treinadora**: entre com a sua conta da OpenRouter (o login abre no navegador, sem copiar chave), escolha a treinadora numa lista que só tem IAs abertas, escolha uma IA baixada no PC (a aluna) e escreva o objetivo, por exemplo "especialista em cibersegurança, código e engenharia reversa". A treinadora trabalha sozinha: aplica uma prova, cria as aulas (exemplos de pergunta e resposta), manda o motor treinar, aplica a prova de novo e repete onde a aluna ainda erra. O treino é de verdade (LoRA nas últimas camadas, feito pelo próprio motor, no seu PC) e a IA treinada aparece na lista de IAs com o nome do treino no fim. Funciona nas IAs Llama e Qwen do motor próprio. Antes de treinar, a IA responde algumas perguntas gerais, e essas respostas entram no treino para ela esquecer menos do que já sabia; quando os exemplos estão aprendidos, o treino para sozinho. Mesmo assim, uma IA treinada com poucos exemplos ainda pode misturar o assunto novo em outras respostas, principalmente as pequenas. As IAs marcadas como grátis na lista não custam nada (têm limite de uso por dia). A conversa do app continua só no PC: a OpenRouter é usada só pela treinadora. Treinar deixa o processador no máximo por bastante tempo.
  - **Cérebro ao vivo**: mande uma mensagem e veja, palavra por palavra, quanto cada bloco da IA (atenção, rede de neurônios, memória) mudou o "pensamento" e para quais palavras anteriores a atenção olhou. São as medidas reais do motor, não uma animação.
  - **Ajuste de comportamento**: dê exemplos de dois jeitos de falar (por exemplo, animado e triste). O motor mede no cérebro a camada em que os dois mais se separam e, nas respostas, empurra a IA para um dos lados, com a força que você escolher. A resposta com e sem o ajuste aparece lado a lado. Muda o jeito, o tom e o estilo; não ensina fatos novos.

<div align="center"><img src="docs/img/12-app-treinadora.png" width="820" alt="Treinar com uma IA treinadora: a treinadora da OpenRouter, a aluna do PC e o objetivo"></div>

<div align="center"><img src="docs/img/11-app-treinar.png" width="820" alt="Página Treinar: o mapa do cérebro do Qwen3 4B com o ajuste animado × triste"></div>

Pela API: `"open_llms": {"cerebro": true}` no pedido de conversa manda o que a IA fez a cada palavra; `POST /v1/ajuste` com `{"model", "a": [...], "b": [...]}` mede o ajuste, e `"open_llms": {"ajuste": 1.5}` usa ele na resposta. `POST /v1/treino` com `{"model", "nome", "exemplos": [{"pergunta", "resposta"}]}` treina um LoRA (`GET /v1/treino` mostra o andamento, `DELETE /v1/treino` para); a IA treinada responde como `"model": "<ia>+<nome>"`, e `GET /v1/lora` lista os treinos salvos.

### Fazer um plugin

Um plugin é uma pasta (ou um repositório Git) com um `plugin.json`, uma pasta `skills/` com uma subpasta por skill e, se quiser, servidores MCP. Plugins feitos para o Claude Code (com `.claude-plugin/plugin.json`) também abrem, mas só as skills e os servidores MCP deles: comandos, agentes e hooks não rodam aqui. `${PLUGIN_DIR}` vira o caminho da pasta do plugin:

```json
{
  "name": "notas",
  "version": "1.0",
  "description": "Resumos e buscas nas suas notas",
  "mcpServers": {
    "notas": { "command": "node", "args": ["${PLUGIN_DIR}/servidor.js"], "env": {} },
    "na-web": { "url": "https://exemplo.com/mcp", "headers": { "Authorization": "Bearer sua-chave" } }
  }
}
```

Os servidores também podem vir num `.mcp.json` ao lado, no mesmo formato.

O app fica em `desktop/` (Rust). Os dados dele (sessões e configurações) ficam na pasta de dados do sistema, em `Open-LLMs`; o caminho aparece em Configurações → Sobre e licenças, junto com os créditos das bibliotecas que ele usa.

### A API do Open-LLMs

O app conversa com o motor por uma API no formato da OpenAI, que você também pode usar em outros programas:

```bash
open-llms api              # http://127.0.0.1:11435/v1
open-llms api --porta 9000
```

`GET /v1/models` lista o catálogo (com o que já está baixado e o que cabe no PC), `GET /v1/status` mostra o estado do motor e `POST /v1/chat/completions` conversa, com ou sem `stream`. O `max_tokens` limita o tamanho da resposta: ela para nesse número de tokens e vem com `finish_reason` igual a `length`. A IA pedida é baixada e carregada sozinha. A API só atende pedidos deste PC.

Também valem `temperature`, `top_p`, `seed`, `stop`, `reasoning_effort`, `response_format` e as **ferramentas** (`tools`, `tool_choice`), com `tool_calls` na resposta e mensagens do papel `tool`. Pedidos com ferramentas ou `response_format` rodam pelo llama.cpp. O que vier com valor inválido dá erro 400.

As IAs que pensam antes de responder têm um limite de 1024 tokens de raciocínio, para não passar minutos pensando na CPU. Para mudar, use `"reasoning_effort"` (`none`, `minimal`, `low`, `medium`, `high` ou `max`, este sem limite) ou o número exato em `"open_llms": {"pensar": 512}` (`0` não pensa, `-1` sem limite). No app, a escolha fica em Configurações → Motor do Open-LLMs.

### Imagens

Quatro IAs da lista veem imagens. As quatro acertaram os testes, feitos no Linux, só com a CPU, com poucas imagens simples de resposta conhecida: formas, cores, contagem e texto escrito. Com fotos de verdade ainda não medimos.

| IA | Baixa a mais na primeira imagem | Testada com imagem |
| --- | --- | --- |
| Qwen3-VL 2B (`qwen3-vl-2b`) | 0,45 GB | sim |
| Gemma 4 E2B (`gemma4-e2b`) | 0,99 GB | sim |
| Gemma 4 E4B (`gemma4-e4b`) | 0,99 GB | sim |
| Gemma 4 12B (`gemma4-12b`) | 0,18 GB | sim |

- Quem já tem um Gemma 4 não baixa a IA de novo: só o arquivo da visão, e só quando mandar a primeira imagem.
- Com imagem na conversa, a resposta sai pelo llama.cpp, porque o motor próprio só lê texto. Na primeira imagem a IA é carregada de novo, e isso leva alguns segundos.
- Na CPU, ler uma imagem leva de alguns segundos a mais de um minuto, conforme a IA e o PC. Imagens com mais de 1 milhão de pontos são reduzidas antes, então letra muito miúda pode se perder.
- As IAs erram, principalmente as pequenas: confira o que for importante.
- A interface do terminal ainda não manda imagens.

Pela API, a imagem vai dentro do pedido, em base64, no formato da OpenAI:

```json
{
  "model": "qwen3-vl-2b",
  "messages": [{"role": "user", "content": [
    {"type": "text", "text": "O que tem nesta imagem?"},
    {"type": "image_url", "image_url": {"url": "data:image/png;base64,..."}}
  ]}]
}
```

São aceitos PNG e JPG, até 20 MB e 50 milhões de pontos cada, 8 por mensagem e 128 MB por pedido. O que a IA não pode receber dá erro 400 explicando o motivo: IA que só lê texto, endereço da internet no lugar da imagem, outro formato, áudio. O `GET /v1/models` diz em `open_llms.visao` quais IAs veem imagens.

### Documentos

A IA responde com base nos seus arquivos. Você adiciona os documentos uma vez; a cada pergunta, o Open-LLMs acha os trechos que têm a ver com ela, entrega para a IA e mostra quais usou. Tudo acontece no seu PC.

- **Lê:** PDF, Word (docx), Excel (xlsx), PowerPoint (pptx), LibreOffice (odt, ods, odp), EPUB, HTML, texto, Markdown, CSV e código.
- **Não lê:** PDF que é só foto de papel (sem texto dentro), arquivos com senha e os formatos antigos do Office (doc, xls, ppt).
- Na primeira vez baixa a EmbeddingGemma 300M (0,33 GB), que entende o sentido dos textos. Ela fecha sozinha depois de 5 minutos parada.
- Uma IA pequena pode errar mesmo com o trecho certo na frente: abra **Consultou** embaixo da resposta para conferir.

Pela API:

| Pedido | O que faz |
|---|---|
| `POST /v1/documentos` com `{"caminho": "C:/Docs"}` | adiciona um arquivo ou uma pasta (até 500 documentos) |
| `GET /v1/documentos` | a biblioteca, o andamento da leitura e o que não deu para ler |
| `GET /v1/documentos/busca?q=pergunta` | só os trechos, sem passar pela IA |
| `DELETE /v1/documentos/<id>` | tira da biblioteca (o arquivo continua no PC) |
| `"open_llms": {"documentos": ["*"]}` no pedido de conversa | responde consultando todos, ou só os ids da lista; os trechos vêm em `open_llms.fontes` |
| `POST /v1/embeddings` | os vetores dos textos, no formato da OpenAI (`"model": "embeddinggemma-300m"`) |

No `/v1/embeddings`, a contagem de tokens em `usage` é estimada.

### Áudio

`POST /v1/audio/transcriptions` escreve o que uma gravação diz, no formato da OpenAI: um formulário com o arquivo em `file` e, se quiser, `language` (ex.: `pt`) e `response_format` (`json` ou `text`).

```bash
curl http://127.0.0.1:11435/v1/audio/transcriptions -F file=@audio.ogg -F language=pt
```

`POST /v1/ler` com `{"caminho": "C:/Audios/reuniao.mp3"}` lê um áudio ou documento que já está no PC e responde em linhas de JSON: o andamento e, no fim, `texto`.

Lê MP3, WAV, FLAC e OGG (inclusive o Opus, dos áudios do WhatsApp), até 200 MB e 4 horas. Não lê M4A. Na primeira vez baixa a Qwen3 ASR 0.6B (1 GB). Tudo acontece no seu PC. Nomes próprios e palavras raras são onde ela mais erra.

`POST /v1/audio/speech` faz o contrário: lê um texto em voz alta, em português, também no formato da OpenAI.

```bash
curl http://127.0.0.1:11435/v1/audio/speech -H "Content-Type: application/json" -d '{"input": "A reunião começa às 9h.", "voice": "feminina"}' -o fala.wav
```

`voice` é `feminina` ou `masculina`, `response_format` é `wav` (padrão) ou `pcm`, e o texto vai até 20 mil letras. Não faz MP3 nem muda a velocidade. Na primeira vez baixa a Pocket TTS (220 MB). Usa só o processador.

### Criar imagens

`POST /v1/images/generations`, no formato da OpenAI, devolve um PNG em base64:

```bash
curl http://127.0.0.1:11435/v1/images/generations -H "Content-Type: application/json" -d '{"prompt": "um farol numa noite de tempestade", "open_llms": {"ia": "qwen3-4b"}}'
```

`size` é `512x512` (padrão), `768x512` ou `512x768`; `seed` repete a mesma imagem; é uma imagem por pedido. `open_llms.ia` é a IA que passa o pedido para o inglês; sem ela, usa a que já estiver ligada, ou manda o texto como veio. `POST /v1/desenhar` recebe o mesmo pedido e responde em linhas de JSON, com o andamento. Pedidos de nudez e sexo são recusados por um filtro de palavras.

## Comandos

| Comando | O que faz |
| --- | --- |
| `open-llms` | Abre a interface |
| `open-llms list` | Lista as IAs e mostra quais cabem neste PC |
| `open-llms pull <id>` | Só baixa a IA |
| `open-llms run <id>` | Baixa, se precisar, e abre o chat |
| `open-llms serve <id>` | Interface web e API em `http://localhost:8080` |
| `open-llms motor qwen3-4b` | Chat no motor próprio (experimental) |
| `open-llms info` | Mostra CPU, RAM e disco detectados |
| `open-llms converter <usuario/modelo>` | Baixa um modelo do Hugging Face e converte (veja abaixo) |
| `open-llms hf-login` | Só para a equipe: guarda a chave do Hugging Face para publicar IAs |
| `open-llms app` | Abre o app de janela (baixa na primeira vez) |
| `open-llms api` | API no formato da OpenAI em `http://127.0.0.1:11435/v1` |
| `open-llms atualizar` | Instala a última versão do Open-LLMs na hora |

Tudo fica em `~/.open-llms`. Para usar outra pasta, defina a variável `OPEN_LLMS_HOME`.

## As IAs

| Família | Modelos | De onde baixa |
| --- | --- | --- |
| Gemma 4 (Google) | 12B, 12B Q3, E4B, E2B | arquivos oficiais do [Google](https://huggingface.co/google) |
| Qwen3 (Alibaba) | 8B, 4B, 1.7B, 0.6B, VL 2B (vê imagens) | arquivos oficiais da [Alibaba](https://huggingface.co/Qwen) |
| Llama (Meta) | 3.1 8B, 3.2 3B, 3.2 1B | arquivos GGUF do [bartowski](https://huggingface.co/bartowski) |
| Phi-4 (Microsoft) | mini, mini Q6 | arquivos GGUF da [Unsloth](https://huggingface.co/unsloth) |
| Nemotron (NVIDIA) | 3.5 Bolt E4B, 3 Nano 4B | arquivos oficiais da [NVIDIA](https://huggingface.co/nvidia) |

Cada IA baixa direto do Hugging Face, dos arquivos da coluna ao lado.

## Trazer outra IA

A lista não limita o que você pode usar. No app, em Configurações → Motor do Open-LLMs → **Trazer outra IA**:

- **Um arquivo do seu PC:** escolha o `.gguf`. Ele fica onde está, sem cópia, e tirar a IA da lista não apaga o arquivo.
- **Do Hugging Face:** procure pelo nome ou cole o endereço da página, veja os tamanhos e o que cabe no seu PC, e escolha um. Ela baixa na primeira mensagem.

Se a IA vê imagens, o arquivo de visão (`mmproj`) é achado sozinho: no repositório, ou na mesma pasta do arquivo quando só há uma IA nela. Vale para as arquiteturas de conversa que o llama.cpp desta versão abre; se ele não conhecer, o app diz qual é. Ainda não entram IAs partidas em vários arquivos nem as que pedem login no Hugging Face.

Pela API: `GET /v1/buscar?q=nome`, `GET /v1/buscar/arquivos?repo=dono/nome`, `POST /v1/ias` com `{"caminho": "C:/IAs/minha.gguf"}` ou `{"repo": "dono/nome", "arquivo": "ia.gguf"}`, e `DELETE /v1/ias/<id>`.

Os arquivos baixados do Hugging Face e o llama.cpp são conferidos pelo SHA256 antes de usar.

## Converter outras IAs

Quer uma IA que não está na lista? O conversor do Open-LLMs pega o modelo original do Hugging Face (os arquivos `.safetensors`) e transforma no formato que o app lê.

No app de janela, a página **Converter** (logo abaixo do Treinar) faz tudo isso sem terminal: cole o nome ou o link da IA (ou escolha uma pasta), escolha o tamanho e clique em Converter. O andamento do download e da conversão aparece na tela, e no fim dá para conversar com ela direto.

![A página Converter do app](docs/img/13-app-converter.png)

No terminal:

```bash
open-llms converter Qwen/Qwen2.5-1.5B-Instruct
```

Ele confere se a arquitetura é suportada antes de baixar, baixa, converte e apaga os originais. A IA aparece no seletor (Ctrl+P) no grupo **Suas IAs**. Roda no llama.cpp e, quando a arquitetura e o tokenizador são dos que ele conhece, também no motor próprio.

- **Compressão:** `q4_0` (padrão, mais leve e rápida), `q4_k` (quase o mesmo tamanho e mais fiel), `q8_0` (mais fiel ainda) ou `f16`. No `q4_k`, a tabela de palavras e as peças cujo tamanho não fecha em 256 ficam em Q8_0. Exemplo: `open-llms converter Qwen/Qwen3-1.7B q8_0`.
- **Arquiteturas:** Qwen3, Qwen2 e Qwen2.5 (incluindo os DeepSeek-R1 Distill feitos sobre o Qwen), Llama (3.x, SmolLM e os de tokenizador SentencePiece, como o Llama 2), Mistral (os antigos, de SentencePiece, e os novos, de tokenizador tekken), Gemma 2 e Gemma 3 (só o texto: a parte de imagem do Gemma 3 4B em diante fica de fora), Nemotron-H da NVIDIA (como o `nvidia/NVIDIA-Nemotron-3-Nano-4B-BF16`) e GPT-OSS da OpenAI (como o `openai/gpt-oss-20b`), inclusive as versões ajustadas por outras pessoas. Mistral antigo, Gemma 2 e 3 e GPT-OSS rodam pelo llama.cpp.
- **Na hora:** quando a conversão termina, a IA já aparece na lista e dá para conversar, sem reabrir o app.
- **GPT-OSS:** o original já vem comprimido em 4 bits (MXFP4), e o conversor guarda os especialistas assim, sem perder nada, em qualquer compressão escolhida. O de 20B baixa 13,8 GB e vira um arquivo de 12 GB; precisa de uns 20 GB de memória e de espaço para os dois no disco. O original também existe pronto, em `ggml-org/gpt-oss-20b-GGUF`: em **Trazer outra IA**, não precisa converter.
- **Pasta local:** também aceita uma pasta com `config.json`, `tokenizer.json` (ou `tokenizer.model`) e os `.safetensors`. Serve para modelos que pedem login no Hugging Face: baixe pelo navegador e converta a pasta.

### IAs da Comunidade

O grupo **Comunidade** do seletor traz IAs convertidas e publicadas pela equipe do Open-LLMs na organização [Openworld-lab do Hugging Face](https://huggingface.co/Openworld-lab). A lista fica em [`catalogo.json`](catalogo.json) e o app baixa ela toda vez que abre, então IAs novas vão aparecendo com o tempo, sem precisar atualizar nada.

Para quem quer uma IA que ainda não está lá, o caminho é o de cima: `open-llms converter` converte só para você, sem conta e sem chave.

<details>
<summary>Para a equipe: como publicar</summary>

```bash
open-llms hf-login                                   # uma vez: chave de escrita do Hugging Face
open-llms converter Qwen/Qwen2.5-1.5B-Instruct --publicar
```

Converte, sobe para `Openworld-lab/<modelo>-GGUF` (com a licença e os créditos do original) e acrescenta a IA em `catalogo.json` pelo `glab` (GitLab CLI). Exige ser membro da Openworld-lab e ter permissão no repositório.

</details>

O resultado sai igual, byte por byte, ao das ferramentas do llama.cpp. Foi conferido em Qwen3 0.6B, Llama 3.2 1B e DeepSeek-R1 Distill 1.5B, nas compressões Q8_0 e Q4_0. No Nemotron 3 Nano 4B, as 263 peças saem com os mesmos nomes e formas do arquivo oficial da NVIDIA, e o llama.cpp e o motor próprio respondem igual com o arquivo convertido. Nos tokenizadores novos (Gemma 3 270M, TinyMistral 248M e SmolLM2 135M), o llama.cpp corta o texto em tokens igual ao tokenizador original, com acentos, números e espaços repetidos.

## O motor próprio

Roda estas IAs, só na CPU:

| Família | Arquitetura | Compressões |
| --- | --- | --- |
| Gemma 4 (12B, E4B, E2B) | atenção deslizante e global, entrada por camada, cache compartilhado | Q4_0, Q6_K, F16 |
| Qwen3 (todas) | GQA, normalização de Q e K | Q4_K, Q6_K, Q8_0 |
| Llama 3.1 e 3.2 (todas) | GQA, RoPE do Llama 3 | Q4_K, Q6_K |
| Phi-4 mini (as duas) | QKV juntos, RoPE parcial e longo | Q4_K, Q5_K, Q6_K |
| Qwen2 e Qwen2.5, DeepSeek-R1 Distill (convertidas) | GQA, bias em Q, K e V | Q4_0, Q8_0, F16 |
| Nemotron 3 Nano (NVIDIA) | híbrida: Mamba2 (memória de estado), atenção sem RoPE e MLP com ReLU² | Q4_K, Q5_0, Q6_K, Q8_0 |
| Nemotron 3.5 Bolt E4B (NVIDIA) | a mesma do Gemma 4 E4B | Q4_K, Q6_K, Q8_0, BF16 |

Velocidade de geração num i5-13420H com 16 GB:

| IA | llama.cpp b13081 | Motor Open-LLMs |
| --- | --- | --- |
| Gemma 4 12B (Q4_0) | 2,11 tokens/s | 1,78 tokens/s (84%) |
| Gemma 4 E4B (Q4_0) | 6,3 tokens/s | 5,2 tokens/s (83%) |
| Gemma 4 E2B (Q4_0) | 12,7 tokens/s | 10,5 tokens/s (83%) |
| Phi-4 mini (Q4_K_M) | 7,1 tokens/s | 6,6 tokens/s (93%) |
| Llama 3.2 1B (Q4_K_M) | 23 tokens/s | 20 tokens/s (86%) |
| Qwen3 0.6B (Q8_0) | 29 tokens/s | 26 tokens/s (89%) |
| Nemotron 3 Nano 4B (Q4_K_M) | 7,1 tokens/s | 4,9 tokens/s (69%) |

Com amostragem gulosa, as respostas saem iguais às do llama.cpp, token por token. Quando duas palavras estão praticamente empatadas, os dois podem escolher diferente, porque arredondam as contas de um jeito um pouco diferente. O tokenizador foi conferido com o do llama.cpp em textos com acento, emoji, código, números e japonês.

O que já está pronto:

- leitor e gravador de GGUF, e o conversor do Hugging Face;
- tokenizadores do Gemma 4 e BPE por bytes (Llama 3, Qwen3, Phi-4 e o corte de texto dos Nemotron);
- Mamba2, a memória de estado das camadas híbridas do Nemotron-H;
- atenção deslizante e global, GQA, RoPE normal, NEOX, parcial e longo;
- kernels AVX2 em assembly para Q4_0, Q8_0, Q4_K, Q5_K, Q6_K e F16;
- divisão de trabalho entre núcleos rápidos e lentos;
- leitura do pedido em bloco nas IAs Llama, Qwen, Phi e DeepSeek: cada parte da IA sai da memória uma vez para até 32 palavras, e não uma vez por palavra. Lê um pedido longo de 2,5 a 3,7 vezes mais rápido, com o mesmo resultado, número por número.

O que falta:

- leitura em bloco no Gemma 4 e no Nemotron, e contas em bloco mais rápidas (a leitura ainda fica atrás da do llama.cpp);
- MTP (adivinhar vários tokens de uma vez);
- kernels NEON para ARM;
- a compressão Q3_K;
- os Nemotron-H com especialistas (como o Nemotron 3 Nano 30B-A3B);
- no conversor: as compressões Q5_K e Q6_K, e a parte de imagem do Gemma 3.

Por que a geração não passa muito disso: na CPU, a cada token o PC lê o modelo inteiro da RAM, então a velocidade da memória é o teto. Para passar dele, é preciso ler menos bytes por token, e esse é o próximo passo.

## Instalar

**Windows:** baixe o [**app do Open-LLMs**](https://gitlab.com/openworld-lab-group/Open-LLMs/-/releases/permalink/latest/downloads/open-llms-app-windows-amd64.exe) (64 bits) e abra. Na primeira vez ele se instala sozinho, sem pedir administrador, baixa o motor das IAs e passa a aparecer no Menu Iniciar e na busca, como qualquer app. O Windows pode avisar "editor desconhecido": clique em **Mais informações** e **Executar assim mesmo**. Depois disso, o arquivo baixado pode ser apagado. Para remover, use **Aplicativos instalados**; as IAs baixadas e as conversas ficam. Para usar sem instalar, abra com `--portatil`.

Ou instale pelo PowerShell, que também põe o `open-llms` no terminal:

```powershell
irm https://gitlab.com/openworld-lab-group/Open-LLMs/-/raw/main/install.ps1 | iex
```

Só o terminal: [programa do terminal](https://gitlab.com/openworld-lab-group/Open-LLMs/-/releases/permalink/latest/downloads/open-llms-windows-amd64.exe) (Windows de 64 bits).

**Linux e Mac**:

```bash
curl -fsSL https://gitlab.com/openworld-lab-group/Open-LLMs/-/raw/main/install.sh | bash
```

No Mac vem só o programa do terminal, que ainda não testamos em um Mac de verdade. O app de janela para Mac, por enquanto, só [compilando](#compilar).

> **Tem a versão 1.0.6 ou anterior?** Rode o instalador uma vez. O GitHub do projeto está fora do ar por enquanto, e só a partir da 1.0.7 o programa também procura atualizações no GitLab. A partir da 1.0.11 ele procura ainda em [outra conta do GitHub](https://github.com/DaviSantosdonato/Open-LLMs/releases) e fica com a versão mais nova que achar.

O instalador põe o `open-llms` (terminal) e o app de janela; o app ganha atalho no Menu Iniciar e na área de trabalho. Depois, abra o app pelo atalho ou um terminal novo e digite `open-llms`. Se preferir, baixe os executáveis direto na página de [releases](https://gitlab.com/openworld-lab-group/Open-LLMs/-/releases).

Depois disso, o programa se atualiza sozinho. O `open-llms` confere ao abrir; o app confere ao abrir e a cada minuto. Se tiver versão nova, baixa, confere o SHA256 e troca o executável; rodar o instalador de novo também deixa tudo na última versão. Para atualizar na hora, use `open-llms atualizar`. Para desligar a atualização automática, defina `OPEN_LLMS_NO_UPDATE=1`.

## Compilar

Para compilar você mesmo, use o [Go](https://go.dev/dl/) 1.27 ou mais novo:

```bash
git clone https://gitlab.com/openworld-lab-group/Open-LLMs.git
cd Open-LLMs
go build ./cmd/open-llms
```

Testes: `go test ./...`. O app de janela compila com o [Rust](https://rustup.rs): `cd desktop && cargo build --release` (testes: `cargo test`). Os prints do README são gerados a partir da própria interface com `scripts/prints/gerar.sh`.

## Licença

Código aberto, sob a licença **MIT** ou a **Apache 2.0**, à sua escolha ([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE)). Cada IA tem a licença do seu fabricante, e o llama.cpp é MIT. A leitura de PDF usa o PDFium (BSD e Apache 2.0), pelo go-pdfium (MIT). A leitura de áudio usa go-mp3 (Apache 2.0), flac (domínio público), oggvorbis e Pion Opus (MIT). A voz é a [Pocket TTS](https://huggingface.co/kyutai/pocket-tts), da Kyutai (CC BY 4.0), convertida para GGUF pela [EryriLabs](https://huggingface.co/EryriLabs/pocket-tts-GGUF), com vozes doadas ao [Unmute Voice Donation Project](https://unmute.sh/voice-donation) (CC0). As imagens usam o [stable-diffusion.cpp](https://github.com/leejet/stable-diffusion.cpp) (MIT), a DreamShaper 8 LCM (CreativeML OpenRAIL-M, que [proíbe alguns usos](https://huggingface.co/spaces/CompVis/stable-diffusion-license)) e a TAESD (MIT).

Parte do **Open World — your universe, open source**.
