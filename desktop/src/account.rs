//! A conta Open World: opcional, para usar IAs na nuvem com credito. Do outro
//! lado ha um painel New API (<https://github.com/QuantumNous/new-api>). Sem ela
//! nada muda: as IAs do PC continuam gratis e sem conta.
//!
//! A senha vai uma vez para o painel, para criar a chave deste app, e nao fica
//! guardada em lugar nenhum. So a chave fica, no cofre de senhas do sistema.
//! O Google e o GitHub abrem no navegador: a pasta app/ do servidor traz a
//! pessoa de volta para ca.
use crate::app::{icon_button, menu_item, App, Bg};
use crate::theme::{self, ic, Palette};
use eframe::egui::{
    self, pos2, vec2, Align, Color32, CornerRadius, Layout, Margin, Rect, RichText,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

mod plans;

/// Id do provedor, como fica guardado no estado.
pub const PROVIDER: &str = "openworld";
/// O endereco publico do painel, quando existir. Vazio: a conta so aparece
/// para quem define OPEN_WORLD_PANEL.
const PANEL: &str = "";
/// O nome da chave na conta da pessoa: da para apagar por la.
const KEY_NAME: &str = "Open-LLMs";
/// O painel aceita uma entrada por 15 minutos; um pouco menos, para nao vencer no caminho.
const SESSION: Duration = Duration::from_secs(14 * 60);
/// O painel aceita poucas perguntas seguidas: antes disso nao pergunta o credito de novo.
const FRESH: Duration = Duration::from_secs(60);
const NAME_MAX: usize = 20;
const PASSWORD_MIN: usize = 8;

/// O que fica guardado no estado do app (a chave nao).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Cloud {
    /// O painel em que a pessoa entrou: a chave so vai para ele.
    pub url: String,
    pub name: String,
    #[serde(default)]
    pub models: Vec<String>,
    /// As assinaturas, como estavam da ultima vez: a chave sozinha nao as mostra.
    #[serde(default)]
    pub subs: Vec<Sub>,
}

impl Cloud {
    pub fn api(&self) -> String {
        format!("{}/v1", self.url)
    }
}

pub fn panel() -> String {
    std::env::var("OPEN_WORLD_PANEL")
        .ok()
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| PANEL.into())
        .trim()
        .trim_end_matches('/')
        .to_string()
}

// ---------- conversa com o painel ----------

#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    /// Nome ou senha errados.
    Wrong,
    /// O nome ja tem dono.
    Taken,
    /// Pede um passo que so o site tem: codigo por e-mail, segundo fator, termos.
    OnSite,
    /// Nao aceita contas novas.
    Closed,
    /// Ainda nao aceita codigos.
    NoCodes,
    BadCode,
    /// O codigo que foi para o e-mail nao confere.
    BadMailCode,
    MailTaken,
    /// O credito nao paga o plano.
    NoCredit,
    /// O plano saiu, ou a pessoa ja assinou quantas vezes podia.
    PlanClosed,
    /// O pedido de assinar saiu e a resposta nao chegou: pode ter valido.
    Unsure,
    /// Precisa entrar de novo.
    Session,
    TooMany,
    Unreachable(String),
    Said(String),
}

impl Problem {
    fn text(&self) -> String {
        match self {
            Problem::Wrong => "Nome ou senha não conferem.",
            Problem::Taken => "Esse nome já tem dono. Escolha outro, ou entre se a conta for sua.",
            Problem::OnSite => "Esta conta pede um passo que só o site tem. Entre por lá, crie uma chave e use aqui em \"Tenho uma chave\".",
            Problem::Closed => "O Open World não está aceitando contas novas agora.",
            Problem::NoCodes => "O Open World ainda não está aceitando códigos.",
            Problem::BadCode => "O código não foi aceito. Confira se copiou inteiro e se ele ainda não foi usado.",
            Problem::BadMailCode => "O código do e-mail não confere ou já venceu. Confira ou peça outro.",
            Problem::MailTaken => "Esse e-mail já tem uma conta. Entre com ela.",
            Problem::NoCredit => "O seu crédito não é suficiente para este plano.",
            Problem::PlanClosed => "Este plano não está mais disponível para a sua conta.",
            Problem::Unsure => "A resposta não chegou, e o plano pode ter sido assinado. Antes de tentar de novo, saia da conta e entre outra vez para ver.",
            Problem::Session => "A entrada venceu. Entre de novo.",
            Problem::TooMany => "Muitas tentativas seguidas. Espere alguns minutos.",
            Problem::Unreachable(e) => return format!("O Open World não respondeu. ({e})"),
            Problem::Said(e) => e,
        }
        .into()
    }
}

/// Como o painel conta e mostra o dinheiro.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coin {
    /// Quantas unidades fazem um dolar.
    per_dollar: f64,
    /// Quantos reais fazem um dolar, quando o painel mostra tudo em reais.
    reais: Option<f64>,
}

impl Coin {
    fn of(status: &Value) -> Coin {
        let number = |k: &str| status[k].as_f64().filter(|n| *n > 0.0);
        let custom =
            status["quota_display_type"] == "CUSTOM" && status["custom_currency_symbol"] == "R$";
        Coin {
            per_dollar: number("quota_per_unit").unwrap_or(500_000.0),
            reais: number("custom_currency_exchange_rate").filter(|_| custom),
        }
    }

    /// "R$ 1,50"; menos de um centavo vira "< R$ 0,01", para nao parecer zero.
    fn show(&self, units: i64) -> String {
        let (sign, rate) = self.reais.map_or(("US$", 1.0), |r| ("R$", r));
        let v = units as f64 / self.per_dollar * rate;
        if v > 0.0 && v < 0.01 {
            return format!("< {sign} 0,01");
        }
        format!("{sign} {}", format!("{v:.2}").replace('.', ","))
    }
}

/// O credito, na unidade do painel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Credit {
    pub left: i64,
    pub used: i64,
    pub coin: Coin,
}

impl Credit {
    fn money(&self, units: i64) -> String {
        self.coin.show(units)
    }
}

/// Um plano a venda. Paga-se com o credito da conta.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    id: i64,
    name: String,
    line: String,
    /// Na unidade do painel, como o credito.
    price: i64,
    /// Quanto da para usar; 0 e sem limite.
    amount: i64,
    lasts: String,
}

/// Uma assinatura da pessoa.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Sub {
    pub name: String,
    pub amount: i64,
    pub used: i64,
    /// Quando acaba, em segundos desde 1970.
    pub until: i64,
}

impl Sub {
    /// Quantos dias faltam, contando o de hoje; 0 e que ja acabou.
    fn days(&self) -> i64 {
        (self.until - chrono::Utc::now().timestamp() + 86_399).max(0) / 86_400
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plans {
    sale: Vec<Plan>,
    mine: Vec<Sub>,
}

fn lasts(p: &Value) -> String {
    let n = p["duration_value"].as_i64().unwrap_or(0);
    let (one, many) = match p["duration_unit"].as_str() {
        Some("month") => ("mês", "meses"),
        Some("year") => ("ano", "anos"),
        Some("day") => ("dia", "dias"),
        Some("hour") => ("hora", "horas"),
        _ => return String::new(),
    };
    format!("{n} {}", if n == 1 { one } else { many })
}

/// So existe na memoria (sem Debug, para o token nao ir parar num log).
#[derive(Clone)]
pub struct Session {
    token: String,
    since: Instant,
}

impl Session {
    fn alive(&self) -> bool {
        self.since.elapsed() < SESSION
    }
}

pub struct Entered {
    pub url: String,
    pub name: String,
    pub key: String,
    pub models: Vec<String>,
    /// Quem entra colando uma chave nao tem entrada para resgatar codigos.
    pub session: Option<Session>,
    pub credit: Option<Credit>,
    pub plans: Option<Plans>,
}

/// So https, ou este PC: a senha e a chave nunca vao abertas pela rede.
fn safe_url(url: &str) -> bool {
    if let Some(rest) = url.strip_prefix("https://") {
        return !rest.is_empty() && !rest.starts_with('/') && !rest.contains('@');
    }
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    !host.contains('@') && matches!(host.split(':').next(), Some("localhost" | "127.0.0.1"))
}

struct Panel {
    url: String,
    agent: ureq::Agent,
}

impl Panel {
    fn new(url: &str) -> Result<Panel, Problem> {
        let url = url.trim().trim_end_matches('/').to_string();
        if !safe_url(&url) {
            return Err(Problem::Unreachable(url));
        }
        // sem redirecionar: a senha vai para este endereco e para nenhum outro
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(15))
            .timeout(Duration::from_secs(30))
            .redirects(0)
            .user_agent("open-llms-app")
            .build();
        Ok(Panel { url, agent })
    }

    fn ask(
        &self,
        method: &str,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> Result<Value, Problem> {
        let mut r = self.agent.request(method, &format!("{}{path}", self.url));
        if !token.is_empty() {
            r = r.set("Authorization", &format!("Bearer {token}"));
        }
        let r = match body {
            Some(b) => r.send_json(b),
            None => r.call(),
        };
        let r = match r {
            Ok(r) | Err(ureq::Error::Status(_, r)) => r,
            Err(ureq::Error::Transport(t)) => {
                return Err(Problem::Unreachable(
                    t.message()
                        .map(String::from)
                        .unwrap_or_else(|| t.kind().to_string()),
                ))
            }
        };
        let code = r.status();
        let mut s = String::new();
        r.into_reader()
            .take(2_000_000)
            .read_to_string(&mut s)
            .map_err(|e| Problem::Unreachable(e.to_string()))?;
        match code {
            401 => return Err(Problem::Session),
            429 => return Err(Problem::TooMany),
            _ => {}
        }
        let v: Value =
            serde_json::from_str(&s).map_err(|_| Problem::Unreachable(format!("HTTP {code}")))?;
        // o uso da chave responde `code: true`; a lista de IAs pode vir so com `data`
        let list = v["data"].is_array() && v["success"] != false;
        if code < 300 && (v["success"] == true || v["code"] == true || list) {
            return Ok(v["data"].clone());
        }
        Err(problem(&v, code))
    }

    fn status(&self) -> Result<Value, Problem> {
        self.ask("GET", "/api/status", "", None)
    }

    fn models(&self, key: &str) -> Result<Vec<String>, Problem> {
        let v = self.ask("GET", "/v1/models", key, None)?;
        let mut l: Vec<String> = v
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| m["id"].as_str().map(String::from))
            .collect();
        l.sort();
        l.dedup();
        Ok(l)
    }

    /// O que sobrou, so com a chave.
    fn credit(&self, key: &str) -> Result<Credit, Problem> {
        let v = self.ask("GET", "/api/usage/token/", key, None)?;
        let user = &v["user_quota"];
        let left = user["total_available"]
            .as_i64()
            .ok_or_else(|| Problem::Said("Esta chave não mostra o crédito.".into()))?;
        Ok(Credit {
            left,
            used: user["total_used"].as_i64().unwrap_or(0),
            coin: Coin::of(&self.status()?),
        })
    }

    /// Os planos a venda e as assinaturas da pessoa: pede a entrada da conta.
    fn plans(&self, token: &str, coin: &Coin) -> Result<Plans, Problem> {
        let list = self.ask("GET", "/api/subscription/plans", token, None)?;
        let own = self.ask("GET", "/api/subscription/self", token, None)?;
        let text = |v: &Value| v.as_str().unwrap_or("").to_string();
        let sale: Vec<Plan> = list
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| &p["plan"])
            .filter(|p| p["allow_balance_pay"] != false)
            .filter_map(|p| {
                Some(Plan {
                    id: p["id"].as_i64()?,
                    name: text(&p["title"]),
                    line: text(&p["subtitle"]),
                    price: (p["price_amount"].as_f64()? * coin.per_dollar).ceil() as i64,
                    amount: p["total_amount"].as_i64()?,
                    lasts: lasts(p),
                })
            })
            .collect();
        let name = |id: &Value| {
            list.as_array()
                .into_iter()
                .flatten()
                .find(|p| p["plan"]["id"] == *id)
                .map(|p| text(&p["plan"]["title"]))
                .unwrap_or_default()
        };
        let mine = own["subscriptions"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|s| &s["subscription"])
            .filter_map(|s| {
                Some(Sub {
                    name: name(&s["plan_id"]),
                    amount: s["amount_total"].as_i64()?,
                    used: s["amount_used"].as_i64()?,
                    until: s["end_time"].as_i64()?,
                })
            })
            .collect();
        Ok(Plans { sale, mine })
    }

    /// Se o servidor tem a pagina que traz o login do navegador de volta para o app.
    fn has_bridge(&self) -> bool {
        self.agent
            .get(&format!("{}/app/logins.json", self.url))
            .call()
            .ok()
            .and_then(|r| r.into_json::<Value>().ok())
            .is_some_and(|v| v["ponte"] == 1)
    }

    /// Com a entrada aceita, pega a chave deste app e o que ela alcanca.
    fn finish(self, v: Value) -> Result<Entered, Problem> {
        // sem token: pede o segundo fator
        let token = v["access_token"]
            .as_str()
            .ok_or(Problem::OnSite)?
            .to_string();
        let key = self.app_key(&token)?;
        let coin = Coin::of(&self.status()?);
        let user = &v["user"];
        let text = |k: &str| user[k].as_str().filter(|t| !t.is_empty());
        Ok(Entered {
            name: text("email").or(text("username")).unwrap_or("").into(),
            // entrou; se a lista falhar agora, "Atualizar" busca de novo
            models: self.models(&key).unwrap_or_default(),
            plans: self.plans(&token, &coin).ok(),
            key,
            session: Some(Session {
                token,
                since: Instant::now(),
            }),
            credit: Some(Credit {
                left: user["quota"].as_i64().unwrap_or(0),
                used: user["used_quota"].as_i64().unwrap_or(0),
                coin,
            }),
            url: self.url,
        })
    }

    /// A chave deste app: a de antes, ou uma nova.
    fn app_key(&self, token: &str) -> Result<String, Problem> {
        let find = || -> Result<Option<i64>, Problem> {
            let v = self.ask("GET", "/api/token/?p=1&page_size=100", token, None)?;
            Ok(v["items"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|t| {
                    t["name"] == KEY_NAME
                        && t["status"] == 1
                        && t["unlimited_quota"] == true
                        && t["expired_time"] == -1
                })
                .and_then(|t| t["id"].as_i64()))
        };
        let id = match find()? {
            Some(id) => id,
            None => {
                // sem limite proprio: quem limita e o credito da conta
                let new = json!({"name": KEY_NAME, "expired_time": -1, "unlimited_quota": true, "allow_user_quota_query": true});
                self.ask("POST", "/api/token/", token, Some(new))?;
                find()?.ok_or_else(|| Problem::Said("O painel não criou a chave.".into()))?
            }
        };
        let v = self.ask("POST", &format!("/api/token/{id}/key"), token, None)?;
        let k = v["key"]
            .as_str()
            .filter(|k| !k.is_empty())
            .ok_or_else(|| Problem::Said("O painel não entregou a chave.".into()))?;
        Ok(if k.starts_with("sk-") {
            k.into()
        } else {
            format!("sk-{k}")
        })
    }
}

fn problem(v: &Value, code: u16) -> Problem {
    // message_key e igual em todas as linguas
    let said = v["message_key"]
        .as_str()
        .filter(|k| !k.is_empty())
        .or(v["message"].as_str())
        .unwrap_or("");
    match said {
        s if s.starts_with("Username or password is incorrect") => Problem::Wrong,
        s if s.starts_with("Username already exists") => Problem::Taken,
        s if s.starts_with("Email verification is enabled") => Problem::OnSite,
        s if s.starts_with("Verification code is incorrect") => Problem::BadMailCode,
        s if s.starts_with("Email address is already in use") => Problem::MailTaken,
        s if s.contains("registration has been disabled") => Problem::Closed,
        s if s.contains("confirm compliance terms") => Problem::NoCodes,
        s if s.starts_with("Redemption failed") => Problem::BadCode,
        s if s.starts_with("Insufficient balance") => Problem::NoCredit,
        s if s.starts_with("Purchase limit for this plan")
            || s.starts_with("Subscription plan is not enabled")
            || s.starts_with("This plan does not allow balance") =>
        {
            Problem::PlanClosed
        }
        "" => Problem::Said(format!("O painel respondeu {code}.")),
        _ => Problem::Said(
            v["message"]
                .as_str()
                .unwrap_or(said)
                .chars()
                .take(300)
                .collect(),
        ),
    }
}

/// O que o painel aceita, para a tela so mostrar o que funciona.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Door {
    /// Contas novas confirmam o e-mail com um codigo.
    email: bool,
    terms: bool,
    privacy: bool,
    /// Nao aceita contas novas com senha.
    closed: bool,
    /// So da para entrar pelo site (captcha).
    on_site: bool,
    /// Os logins pelo navegador: (id, nome).
    social: Vec<(String, String)>,
}

fn door(p: &Panel) -> Result<Door, Problem> {
    let s = p.status()?;
    let on = |k: &str| s[k] == true;
    let mut social = Vec::new();
    for o in s["custom_oauth_providers"].as_array().into_iter().flatten() {
        if let (Some(id), Some(name)) = (o["slug"].as_str(), o["name"].as_str()) {
            social.push((id.to_string(), name.to_string()));
        }
    }
    if on("github_oauth") {
        social.push(("github".into(), "GitHub".into()));
    }
    // o Google primeiro: e o que mais gente tem
    social.sort_by_key(|(id, _)| (id != "google", id != "github", id != "gitlab"));
    if !social.is_empty() && !p.has_bridge() {
        social.clear();
    }
    Ok(Door {
        email: on("email_verification"),
        terms: on("user_agreement_enabled"),
        privacy: on("privacy_policy_enabled"),
        closed: s["register_enabled"] == false || s["password_register_enabled"] == false,
        on_site: on("turnstile_check") || on("password_login_encryption_enabled"),
        social,
    })
}

/// O que a conta nova leva alem da senha.
struct New {
    email: String,
    code: String,
}

/// Um nome de conta a partir do e-mail: o painel pede um, e so aceita 20 letras.
fn name_from(email: &str) -> String {
    let base: String = email
        .split('@')
        .next()
        .unwrap_or("")
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(12)
        .collect();
    let mut b = [0u8; 4];
    let _ = getrandom::getrandom(&mut b);
    format!(
        "{}-{:07}",
        base.to_lowercase(),
        u32::from_le_bytes(b) % 10_000_000
    )
}

/// Entra na conta, criando antes se for nova. `who` e o nome ou o e-mail.
fn enter(url: &str, who: &str, password: &str, new: Option<New>) -> Result<Entered, Problem> {
    let p = Panel::new(url)?;
    let d = door(&p)?;
    if d.on_site {
        return Err(Problem::OnSite);
    }
    let mut who = who.trim().to_string();
    if let Some(n) = new {
        if d.closed {
            return Err(Problem::Closed);
        }
        let mut body = json!({"username": who, "password": password});
        if d.email {
            who = name_from(&n.email);
            body = json!({"username": who, "password": password, "email": n.email.trim(), "verification_code": n.code.trim()});
        }
        p.ask("POST", "/api/user/register", "", Some(body))?;
    }
    let v = p.ask(
        "POST",
        "/api/user/login",
        "",
        Some(json!({"username": who, "password": password})),
    )?;
    p.finish(v)
}

fn send_code(url: &str, email: &str) -> Result<(), Problem> {
    let path = format!("/api/verification?email={}", crate::mcp_auth::enc(email));
    Panel::new(url)?.ask("GET", &path, "", None).map(|_| ())
}

/// Entra pelo navegador (Google, GitHub): abre a pagina e espera ela voltar.
fn enter_social(
    url: &str,
    login: &str,
    cancel: &AtomicBool,
    open: impl Fn(&str),
) -> Result<Entered, Problem> {
    let said = |e: std::io::Error| Problem::Said(e.to_string());
    let p = Panel::new(url)?;
    let v = p.ask(
        "POST",
        "/api/oauth/state",
        "",
        Some(json!({"provider": login, "intent": "login"})),
    )?;
    let state = v["flow_token"]
        .as_str()
        .ok_or_else(|| Problem::Said("O painel não abriu o login.".into()))?;
    let srv = std::net::TcpListener::bind("127.0.0.1:0").map_err(said)?;
    let port = srv.local_addr().map_err(said)?.port();
    let enc = crate::mcp_auth::enc;
    open(&format!(
        "{}/app/entrar.html?login={}&estado={}&porta={port}",
        p.url,
        enc(login),
        enc(state)
    ));
    let back = wait_browser(srv, state, cancel)?;
    // o painel troca o codigo com o Google ou o GitHub e devolve a entrada
    let v = p.ask(
        "GET",
        &format!("/api/oauth/{}?{back}", enc(login)),
        "",
        None,
    )?;
    p.finish(v)
}

const PAGE: &str = "<!doctype html><html lang=pt-BR><meta charset=utf-8><meta name=viewport content='width=device-width'><title>Open World</title><style>:root{color-scheme:light dark}body{margin:0;min-height:100vh;display:grid;place-items:center;font:16px/1.5 system-ui;text-align:center}</style><div><h1>AVISO</h1><p>Pode fechar esta aba.</p></div></html>";

/// Espera o navegador voltar com a resposta deste login. Devolve o que veio
/// depois do `?`, para o painel conferir.
fn wait_browser(
    srv: std::net::TcpListener,
    state: &str,
    cancel: &AtomicBool,
) -> Result<String, Problem> {
    srv.set_nonblocking(true)
        .map_err(|e| Problem::Said(e.to_string()))?;
    let end = Instant::now() + Duration::from_secs(300);
    let mark = format!("state={}", crate::mcp_auth::enc(state));
    while Instant::now() < end && !cancel.load(Ordering::Relaxed) {
        let Ok((mut s, _)) = srv.accept() else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        let _ = s.set_nonblocking(false);
        let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
        let mut line = String::new();
        let _ = BufReader::new((&s).take(16_384)).read_line(&mut line);
        let query = line
            .split_whitespace()
            .nth(1)
            .and_then(|t| t.strip_prefix("/callback?"))
            .unwrap_or("");
        let has = |start: &str| query.split('&').any(|q| q.starts_with(start));
        // so vale a volta deste login; qualquer outra coisa que bater na porta e ignorada
        let mine = query
            .split('&')
            .any(|q| q == mark || q == format!("state={state}"));
        let (code, title) = match mine {
            false => ("404 Not Found", "Endereço errado."),
            true if has("code=") => ("200 OK", "Pronto! Volte ao Open-LLMs."),
            true => ("200 OK", "O login foi cancelado."),
        };
        let page = PAGE.replace("AVISO", title);
        let _ = write!(s, "HTTP/1.1 {code}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
        if mine && has("code=") {
            return Ok(query.to_string());
        } else if mine {
            return Err(Problem::Said("O login foi cancelado.".into()));
        }
    }
    Err(Problem::Said("O login não terminou. Tente de novo.".into()))
}

/// Entra com uma chave feita no site.
fn enter_by_key(url: &str, key: &str) -> Result<Entered, Problem> {
    let p = Panel::new(url)?;
    let models = p.models(key).map_err(|e| match e {
        Problem::Session => Problem::Said("O Open World não aceitou esta chave.".into()),
        e => e,
    })?;
    Ok(Entered {
        name: String::new(),
        key: key.into(),
        models,
        session: None,
        credit: p.credit(key).ok(),
        plans: None,
        url: p.url,
    })
}

/// Troca um codigo por credito; diz quantas unidades entraram.
fn redeem(url: &str, session: &Session, code: &str) -> Result<i64, Problem> {
    if !session.alive() {
        return Err(Problem::Session);
    }
    let v = Panel::new(url)?.ask(
        "POST",
        "/api/user/topup",
        &session.token,
        Some(json!({"key": code.trim()})),
    )?;
    v.as_i64()
        .ok_or_else(|| Problem::Said("O painel não disse quanto entrou.".into()))
}

/// Assina um plano com o credito da conta. `None`: assinou, e a lista nova nao veio.
fn subscribe(url: &str, session: &Session, id: i64, coin: &Coin) -> Result<Option<Plans>, Problem> {
    if !session.alive() {
        return Err(Problem::Session);
    }
    let p = Panel::new(url)?;
    p.ask(
        "POST",
        "/api/subscription/balance/pay",
        &session.token,
        Some(json!({"plan_id": id})),
    )
    .map_err(|e| match e {
        Problem::Unreachable(_) => Problem::Unsure,
        e => e,
    })?;
    Ok(p.plans(&session.token, coin).ok())
}

/// Troca o erro da conversa na nuvem por um que diz o que fazer.
pub fn chat_error(e: String) -> String {
    let l = e.to_lowercase();
    let over = l.contains("quota")
        && ["insufficient", "not enough", "exhausted"]
            .iter()
            .any(|w| l.contains(w));
    if over {
        "O crédito da sua conta Open World acabou. Resgate um código em Configurações > Conta, ou escolha uma IA deste PC, que é grátis.".into()
    } else if l.starts_with("o servidor respondeu 401") {
        "O Open World não aceitou mais a chave deste app. Saia e entre de novo em Configurações > Conta.".into()
    } else {
        e
    }
}

// ---------- onde a chave fica ----------

/// Nos testes, so na memoria: nunca o cofre de verdade da pessoa.
#[cfg(test)]
mod vault {
    use std::sync::Mutex;
    static KEY: Mutex<Option<String>> = Mutex::new(None);
    pub fn get() -> Option<String> {
        KEY.lock().unwrap().clone()
    }
    pub fn set(k: &str) -> Result<(), String> {
        *KEY.lock().unwrap() = Some(k.into());
        Ok(())
    }
    pub fn forget() -> Result<(), String> {
        *KEY.lock().unwrap() = None;
        Ok(())
    }
}

/// Windows e Mac: o cofre de senhas do sistema.
#[cfg(all(not(test), any(windows, target_os = "macos")))]
mod vault {
    fn entry() -> Result<keyring::Entry, String> {
        // com outra pasta de dados, outra conta: uma nao mexe na chave da outra
        let user = match std::env::var("OPEN_LLMS_APP_DATA") {
            Ok(d) if !d.is_empty() => format!("{}@{d}", super::PROVIDER),
            _ => super::PROVIDER.to_string(),
        };
        keyring::Entry::new("Open-LLMs", &user).map_err(|e| e.to_string())
    }
    pub fn get() -> Option<String> {
        entry().ok()?.get_password().ok()
    }
    pub fn set(k: &str) -> Result<(), String> {
        entry()?.set_password(k).map_err(|e| e.to_string())
    }
    pub fn forget() -> Result<(), String> {
        match entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

/// Linux: um arquivo que so a pessoa le (nem todo Linux tem um cofre ligado).
#[cfg(all(not(test), not(any(windows, target_os = "macos"))))]
mod vault {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    fn file() -> std::path::PathBuf {
        crate::model::data_dir().join("openworld-chave")
    }
    pub fn get() -> Option<String> {
        std::fs::read_to_string(file())
            .ok()
            .filter(|k| !k.is_empty())
    }
    pub fn set(k: &str) -> Result<(), String> {
        // apaga antes: a permissao so vale para arquivo novo
        forget()?;
        std::fs::create_dir_all(crate::model::data_dir()).map_err(|e| e.to_string())?;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(file())
            .and_then(|mut f| f.write_all(k.as_bytes()))
            .map_err(|e| e.to_string())
    }
    pub fn forget() -> Result<(), String> {
        match std::fs::remove_file(file()) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}

pub fn key() -> Option<String> {
    vault::get()
}

// ---------- a tela ----------

pub enum Told {
    Door(Result<Door, Problem>),
    MailSent(Result<(), Problem>),
    Entered(Result<Entered, Problem>),
    Fresh(Result<(Vec<String>, Credit, Option<Plans>), Problem>),
    Redeemed(Result<i64, Problem>),
    /// O plano pedido e o que veio.
    Subscribed(Plan, Result<Option<Plans>, Problem>),
}

/// O que a tela da conta tem na mao; nada daqui vai para o disco.
#[derive(Default)]
pub struct Form {
    /// A janela de entrar esta aberta.
    open: bool,
    door: Option<Door>,
    pub looking: bool,
    /// Criando uma conta, e nao entrando.
    new: bool,
    /// O nome da conta ou o e-mail.
    name: String,
    password: String,
    mail_code: String,
    /// O e-mail para onde o codigo foi.
    sent_to: String,
    accept: bool,
    code: String,
    by_key: bool,
    key: String,
    session: Option<Session>,
    credit: Option<Credit>,
    sale: Vec<Plan>,
    /// Os planos podem ser assinados. Desligado, so aparecem como "Em breve".
    on_sale: bool,
    /// O plano que espera a pessoa confirmar.
    confirm: Option<i64>,
    /// A janela dos planos esta aberta.
    pub plans: bool,
    /// Entrando para ver os planos.
    then_plans: bool,
    asked: Option<Instant>,
    busy: bool,
    /// Esperando o navegador; ligado, desiste.
    browser: Option<Arc<AtomicBool>>,
    /// O numero do pedido de agora: a resposta de um que a pessoa largou nao vale.
    turn: u64,
    error: String,
    good: String,
}

impl Form {
    fn fail(&mut self, p: Problem) {
        if p == Problem::Session {
            self.session = None;
        }
        self.good.clear();
        self.error = p.text();
    }

    fn clean(&mut self) {
        self.error.clear();
        self.good.clear();
    }

    /// Larga o login do navegador.
    fn drop_browser(&mut self) {
        if let Some(c) = self.browser.take() {
            c.store(true, Ordering::Relaxed);
            self.busy = false;
            self.turn += 1;
        }
    }
}

impl App {
    /// Da para entrar: ha um painel, ou alguem ja entrou.
    pub fn account_offered(&self) -> bool {
        self.st.cloud.is_some() || !panel().is_empty()
    }

    /// O painel da vez: quem ja entrou volta para o mesmo.
    fn account_panel(&self) -> String {
        match &self.st.cloud {
            Some(c) => c.url.clone(),
            None => panel(),
        }
    }

    /// Abre a janela de entrar, no meio da tela.
    pub fn account_open(&mut self, new: bool) {
        let nowhere = !self.account_offered();
        let f = &mut self.account;
        f.open = true;
        f.new = new;
        f.by_key = false;
        f.clean();
        if nowhere {
            // a janela abre do mesmo jeito; o que se aperta nela avisa que ainda nao ha servidor
            f.door = Some(Door {
                email: true,
                social: [
                    ("google", "Google"),
                    ("github", "GitHub"),
                    ("gitlab", "GitLab"),
                ]
                .map(|(id, name)| (id.into(), name.into()))
                .into(),
                ..Default::default()
            });
        } else {
            self.account_look();
        }
    }

    /// Avisa que nao ha servidor com quem falar, quando nao ha.
    fn account_nowhere(&mut self) -> bool {
        let nowhere = self.account_panel().is_empty();
        if nowhere {
            self.account.clean();
            self.account.error =
                "O servidor das contas ainda não está no ar. Tente mais tarde.".into();
        }
        nowhere
    }

    fn account_look(&mut self) {
        if self.account.looking {
            return;
        }
        self.account.looking = true;
        let (url, tx, ctx) = (self.account_panel(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let d = Panel::new(&url).and_then(|p| door(&p));
            let _ = tx.send(Bg::Account(0, Told::Door(d)));
            ctx.request_repaint();
        });
    }

    fn account_close(&mut self) {
        let f = &mut self.account;
        f.drop_browser();
        f.open = false;
        f.then_plans = false;
        f.password.clear();
        f.key.clear();
        f.clean();
    }

    fn account_ask(&mut self, job: impl FnOnce() -> Told + Send + 'static) {
        if self.account.busy {
            return;
        }
        self.account.busy = true;
        self.account.turn += 1;
        self.account.clean();
        let (turn, tx, ctx) = (self.account.turn, self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Bg::Account(turn, job()));
            ctx.request_repaint();
        });
    }

    fn account_social(&mut self, login: String) {
        if self.account.busy || self.account_nowhere() {
            return;
        }
        let url = self.account_panel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.account.browser = Some(cancel.clone());
        self.account_ask(move || {
            Told::Entered(enter_social(&url, &login, &cancel, |u| {
                crate::tools::open_external(u)
            }))
        });
    }

    fn account_mail_code(&mut self) {
        let (url, to) = (self.account_panel(), self.account.name.trim().to_string());
        self.account.sent_to = to.clone();
        self.account_ask(move || Told::MailSent(send_code(&url, &to)));
    }

    fn account_enter(&mut self) {
        if self.account_nowhere() {
            return;
        }
        let url = self.account_panel();
        let f = &mut self.account;
        let Some(d) = f.door.clone().filter(|_| !f.busy) else {
            return;
        };
        if f.by_key {
            let key = f.key.trim().to_string();
            if key.is_empty() {
                f.error = "Cole a chave.".into();
                return;
            }
            return self.account_ask(move || Told::Entered(enter_by_key(&url, &key)));
        }
        let (name, password, new) = (f.name.trim().to_string(), f.password.clone(), f.new);
        let mail = new && d.email;
        let (at, dot) = (name.find('@'), name.rfind('.'));
        let wrong = if mail && !(at > Some(0) && dot > at && !name.contains(char::is_whitespace)) {
            "Escreva o seu e-mail, como voce@exemplo.com."
        } else if name.is_empty() || password.is_empty() {
            "Preencha todos os campos."
        } else if new && !mail && name.chars().count() > NAME_MAX {
            "O nome pode ter até 20 letras."
        } else if new && password.chars().count() < PASSWORD_MIN {
            "A senha precisa ter pelo menos 8 letras ou números."
        } else if new && (d.terms || d.privacy) && !f.accept {
            "Para criar a conta, leia e aceite os termos."
        } else {
            ""
        };
        if !wrong.is_empty() {
            f.error = wrong.into();
            return;
        }
        if mail && f.sent_to != name {
            return self.account_mail_code();
        }
        let code = f.mail_code.trim().to_string();
        if mail && code.is_empty() {
            f.error = "Escreva o código que chegou no e-mail.".into();
            return;
        }
        let extra = new.then(|| New {
            email: name.clone(),
            code,
        });
        self.account_ask(move || Told::Entered(enter(&url, &name, &password, extra)));
    }

    fn account_redeem(&mut self) {
        let (Some(c), Some(s)) = (&self.st.cloud, self.account.session.clone()) else {
            return;
        };
        let (url, code) = (c.url.clone(), self.account.code.trim().to_string());
        if !code.is_empty() {
            self.account_ask(move || Told::Redeemed(redeem(&url, &s, &code)));
        }
    }

    fn account_subscribe(&mut self, plan: Plan) {
        let f = &mut self.account;
        let (Some(c), Some(s), Some(cr)) = (&self.st.cloud, f.session.clone(), f.credit) else {
            return;
        };
        f.confirm = None;
        let url = c.url.clone();
        self.account_ask(move || {
            let got = subscribe(&url, &s, plan.id, &cr.coin);
            Told::Subscribed(plan, got)
        });
    }

    pub fn account_refresh(&mut self) {
        let Some(url) = self.st.cloud.as_ref().map(|c| c.url.clone()) else {
            return;
        };
        if self.account.busy {
            return;
        }
        self.account.asked = Some(Instant::now());
        let session = self.account.session.clone().filter(|s| s.alive());
        self.account_ask(move || {
            Told::Fresh((|| {
                let key = key().ok_or(Problem::Session)?;
                let p = Panel::new(&url)?;
                let credit = p.credit(&key)?;
                let plans = session.and_then(|s| p.plans(&s.token, &credit.coin).ok());
                Ok((p.models(&key)?, credit, plans))
            })())
        });
    }

    fn account_leave(&mut self) {
        if let Err(e) = vault::forget() {
            self.account.error = format!("Não consegui apagar a chave deste PC: {e}");
            return;
        }
        self.account = Form::default();
        self.st.leave_cloud();
        self.st.save();
        self.load_catalog();
    }

    pub fn account_told(&mut self, turn: u64, told: Told) {
        let f = &mut self.account;
        if let Told::Door(d) = told {
            f.looking = false;
            match d {
                Ok(d) => f.door = Some(d),
                Err(p) => f.fail(p),
            }
            return;
        }
        if turn != f.turn {
            return;
        }
        f.busy = false;
        f.browser = None;
        match told {
            Told::Door(_) => {}
            Told::MailSent(Ok(())) => {
                f.good = format!("Mandamos um código para {}. Olhe também no spam. Se não chegar, talvez esse e-mail já tenha conta.", f.sent_to);
            }
            Told::MailSent(Err(p)) => {
                f.sent_to.clear();
                f.fail(p);
            }
            Told::Entered(Ok(e)) => {
                if let Err(e) = vault::set(&e.key) {
                    f.error = format!("O cofre de senhas do sistema não guardou a chave: {e}");
                    return;
                }
                let plans = e.plans.unwrap_or_default();
                *f = Form {
                    on_sale: f.on_sale,
                    // com a chave so, nao ha entrada para comprar
                    plans: f.then_plans && e.session.is_some(),
                    sale: plans.sale,
                    session: e.session,
                    credit: e.credit,
                    asked: Some(Instant::now()),
                    ..Default::default()
                };
                self.st.cloud = Some(Cloud {
                    url: e.url,
                    name: e.name,
                    models: e.models,
                    subs: plans.mine,
                });
                self.st.save();
            }
            Told::Fresh(Ok((models, credit, plans))) => {
                f.credit = Some(credit);
                if let Some(c) = &mut self.st.cloud {
                    c.models = models;
                }
                self.account_plans(plans);
            }
            Told::Subscribed(plan, Ok(plans)) => {
                if let Some(c) = &mut f.credit {
                    c.left -= plan.price;
                }
                f.good = format!("Pronto! Você assinou o plano {}.", plan.name);
                self.account_plans(plans);
            }
            Told::Subscribed(_, Err(p)) => f.fail(p),
            Told::Redeemed(Ok(units)) => {
                f.code.clear();
                if let Some(c) = &mut f.credit {
                    c.left += units;
                    f.good = format!("Código aceito: {} a mais.", c.money(units));
                } else {
                    f.good = "Código aceito.".into();
                }
            }
            Told::Entered(Err(p)) | Told::Fresh(Err(p)) | Told::Redeemed(Err(p)) => f.fail(p),
        }
    }

    fn account_plans(&mut self, plans: Option<Plans>) {
        let (Some(new), Some(c)) = (plans, &mut self.st.cloud) else {
            return;
        };
        self.account.sale = new.sale;
        c.subs = new.mine;
        self.st.save();
    }

    /// O cartao da conta, em Configuracoes > Conta.
    pub fn account_card(&mut self, ui: &mut egui::Ui, p: &Palette) {
        ui.set_width(ui.available_width());
        ui.label(
            RichText::new("Conta Open World (opcional)")
                .font(theme::strong(15.0))
                .color(p.text_strong),
        );
        ui.add_space(6.0);
        let small = |ui: &mut egui::Ui, t: &str| {
            ui.label(RichText::new(t).color(p.muted).size(13.0));
        };
        small(ui, "Para usar IAs grandes na nuvem, com crédito. As IAs deste PC continuam grátis e sem conta. Quando você escolhe uma IA da nuvem, a conversa e os arquivos que você anexar saem deste PC.");
        ui.add_space(12.0);
        match self.st.cloud.clone() {
            None => {
                ui.horizontal(|ui| {
                    if theme::primary_button(ui, p, "Criar conta", true).clicked() {
                        self.account_open(true);
                    }
                    if theme::ghost_button(ui, p, "Já tenho conta", true).clicked() {
                        self.account_open(false);
                    }
                });
                if !self.account.on_sale {
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        small(ui, "Assinaturas");
                        theme::badge(ui, "EM BREVE", p.warn_ink, p.warn_subtle);
                    });
                }
                if !self.account.error.is_empty() && !self.account.open {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(&self.account.error)
                            .color(p.danger_ink)
                            .size(13.0),
                    );
                }
                return;
            }
            Some(c) => self.account_in(ui, p, &c),
        }
        let f = &self.account;
        if f.busy && !f.open && !f.plans {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.spinner();
                small(ui, "Conectando…");
            });
        }
        if !f.error.is_empty() && !f.open && !f.plans {
            ui.add_space(6.0);
            ui.label(RichText::new(&f.error).color(p.danger_ink).size(13.0));
        }
        if !f.good.is_empty() && !f.plans {
            ui.add_space(6.0);
            ui.label(RichText::new(&f.good).color(p.ok_ink).size(13.0));
        }
        ui.add_space(8.0);
        let site = self.account_panel();
        if ui.link("Abrir a conta no site").clicked() {
            crate::tools::open_external(&site);
        }
    }

    /// Quem ja entrou: o credito, as IAs e os codigos.
    fn account_in(&mut self, ui: &mut egui::Ui, p: &Palette, c: &Cloud) {
        if self.account.asked.is_none() {
            self.account_refresh();
        }
        let who = if c.name.is_empty() {
            "Conta conectada neste PC.".to_string()
        } else {
            format!("Você entrou como {}.", c.name)
        };
        ui.label(RichText::new(who).color(p.text));
        ui.add_space(10.0);
        self.account_tiles(ui, p, c);
        ui.add_space(8.0);
        let f = &self.account;
        let stale = f.asked.is_none_or(|a| a.elapsed() > FRESH);
        let busy = f.busy;
        ui.horizontal_wrapped(|ui| {
            if self.account.on_sale && theme::primary_button(ui, p, "Ver planos", !busy).clicked() {
                self.plans_open();
            }
            if theme::ghost_button(ui, p, "Resgatar código", !busy).clicked() {
                self.plans_open();
            }
            if theme::ghost_button(ui, p, "Atualizar", !busy && stale).clicked() {
                self.account_refresh();
            }
            if theme::ghost_button(ui, p, "Sair da conta", !busy).clicked() {
                self.account_leave();
            }
        });
        if self.st.cloud.is_none() {
            return;
        }
        ui.add_space(14.0);
        ui.label(
            RichText::new("IAs da nuvem")
                .font(theme::strong(14.0))
                .color(p.text_strong),
        );
        if c.models.is_empty() {
            ui.label(
                RichText::new("O Open World ainda não tem IAs para esta conta.")
                    .color(p.text3)
                    .size(13.0),
            );
        }
        if self.cloud_rows(ui, p, "") {
            self.notify("IA escolhida");
        }
    }

    /// As IAs da nuvem, uma por linha. Diz se a pessoa escolheu uma.
    pub fn cloud_rows(&mut self, ui: &mut egui::Ui, p: &Palette, filter: &str) -> bool {
        let models = self
            .st
            .cloud
            .as_ref()
            .map(|c| c.models.clone())
            .unwrap_or_default();
        let mut picked = false;
        for m in models.iter().filter(|m| m.to_lowercase().contains(filter)) {
            let sel = self.st.model_provider == PROVIDER && self.st.model == *m;
            if menu_item(ui, p, Some((ic::GLOBE, p.primary_ink)), m, None, sel) {
                self.st.model_provider = PROVIDER.into();
                self.st.model = m.clone();
                picked = true;
            }
        }
        picked
    }

    /// A janela de entrar ou criar conta, no meio da tela.
    pub fn account_modal(&mut self, ctx: &egui::Context, p: &Palette) {
        if !self.account.open {
            return;
        }
        let modal = egui::Modal::new(egui::Id::new("conta-open-world"))
            .backdrop_color(Color32::from_black_alpha(if p.dark { 170 } else { 110 }))
            .frame(
                egui::Frame::new()
                    .fill(p.panel)
                    .stroke(egui::Stroke::new(1.0_f32, p.panel_border))
                    .corner_radius(CornerRadius::same(20))
                    .shadow(theme::popover_shadow(p))
                    .inner_margin(Margin {
                        left: 32,
                        right: 32,
                        top: 16,
                        bottom: 26,
                    }),
            )
            .show(ctx, |ui| {
                ui.set_width(348.0);
                // sem o minimo, a janela fica do tamanho da primeira vez, com o "carregando"
                let room = ctx.screen_rect().height() - 90.0;
                egui::ScrollArea::vertical()
                    .max_height(room)
                    .min_scrolled_height(room)
                    .show(ui, |ui| self.account_window(ui, p))
                    .inner
            });
        if modal.inner || modal.should_close() {
            self.account_close();
        }
    }

    /// Diz se e para fechar.
    fn account_window(&mut self, ui: &mut egui::Ui, p: &Palette) -> bool {
        let mut close = false;
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            close = icon_button(ui, ic::CLOSE, 28.0, 11.0, p.muted, p.hover)
                .on_hover_text("Fechar (Esc)")
                .clicked();
        });
        let f = &self.account;
        let (new, by_key) = (f.new && !f.by_key, f.by_key);
        let again = self.st.cloud.is_some();
        ui.vertical_centered(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(64.0, 64.0), egui::Sense::hover());
            theme::logo(ui, r);
            ui.add_space(12.0);
            let title = match (new, by_key) {
                (true, _) => "Crie sua conta",
                (_, true) => "Entre com uma chave",
                _ => "Entre na sua conta",
            };
            ui.label(
                RichText::new(title)
                    .font(theme::strong(23.0))
                    .color(p.text_strong),
            );
            ui.add_space(2.0);
            let sub = if again {
                "Para assinar ou resgatar um código, entre de novo."
            } else {
                "IAs grandes na nuvem, com crédito.\nAs do seu PC continuam grátis."
            };
            ui.label(RichText::new(sub).color(p.muted).size(13.5));
        });
        ui.add_space(18.0);

        let Some(d) = self.account.door.clone() else {
            ui.vertical_centered(|ui| {
                if self.account.looking {
                    ui.spinner();
                } else {
                    message(ui, &self.account.error, p.danger_ink, p.danger_subtle);
                    ui.add_space(10.0);
                    if wide(ui, p, "Tentar de novo", None, true, true) {
                        self.account.clean();
                        self.account_look();
                    }
                }
            });
            return close;
        };

        if self.account.browser.is_some() {
            ui.vertical_centered(|ui| {
                ui.add_space(10.0);
                ui.add(egui::Spinner::new().size(26.0).color(p.primary));
                ui.add_space(12.0);
                ui.label(
                    RichText::new("Termine de entrar no navegador")
                        .font(theme::strong(15.0))
                        .color(p.text_strong),
                );
                ui.label(
                    RichText::new("Depois é só voltar para cá.")
                        .color(p.muted)
                        .size(13.0),
                );
            });
            ui.add_space(18.0);
            if wide(ui, p, "Cancelar", None, false, true) {
                self.account.drop_browser();
            }
            return close;
        }

        let idle = !self.account.busy;
        if !by_key && !d.social.is_empty() {
            for (id, name) in &d.social {
                let text = format!("Continuar com {name}");
                if wide(ui, p, &text, Some(id), false, idle) {
                    // o botao vale como aceite so se a pessoa marcou a caixa
                    if new && (d.terms || d.privacy) && !self.account.accept {
                        self.account.error = "Para criar a conta, leia e aceite os termos.".into();
                    } else {
                        self.account_social(id.clone());
                    }
                }
                ui.add_space(8.0);
            }
            divider(ui, p, if d.email { "ou com e-mail" } else { "ou" });
        }

        let f = &mut self.account;
        let mut go = false;
        let mut resend = false;
        if by_key {
            go |= labeled(ui, p, "Chave criada no site", &mut f.key, "sk-…", true);
        } else if d.on_site {
            message(ui, &Problem::OnSite.text(), p.warn_ink, p.warn_subtle);
        } else if new && d.closed {
            message(ui, &Problem::Closed.text(), p.warn_ink, p.warn_subtle);
        } else {
            let (label, hint) = match (d.email, new) {
                (true, true) => ("E-mail", "voce@exemplo.com"),
                (true, false) => ("E-mail ou nome da conta", "voce@exemplo.com"),
                _ => ("Nome da conta", "Até 20 letras"),
            };
            go |= labeled(ui, p, label, &mut f.name, hint, false);
            let hint = if new { "8 letras ou mais" } else { "" };
            go |= labeled(ui, p, "Senha", &mut f.password, hint, true);
            if new && d.email && !f.sent_to.is_empty() && f.sent_to == f.name.trim() {
                go |= labeled(
                    ui,
                    p,
                    "Código que chegou no e-mail",
                    &mut f.mail_code,
                    "",
                    false,
                );
                resend = link(ui, p, "Mandar outro código");
                ui.add_space(8.0);
            }
        }
        let site = self.account_panel();
        let f = &mut self.account;
        if new && (d.terms || d.privacy) {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.checkbox(&mut f.accept, "Li e aceito");
                let page = |ui: &mut egui::Ui, text: &str, path: &str| {
                    if link(ui, p, text) {
                        crate::tools::open_external(&format!("{site}{path}"));
                    }
                };
                if d.terms {
                    page(ui, "os termos de uso", "/user-agreement");
                }
                if d.terms && d.privacy {
                    ui.label("e");
                }
                if d.privacy {
                    page(ui, "a política de privacidade", "/privacy-policy");
                }
            });
            ui.add_space(8.0);
        }
        if !new && !by_key && !d.social.is_empty() && (d.terms || d.privacy) {
            // quem entra pelo Google ou GitHub pela primeira vez cria a conta aqui mesmo
            ui.label(
                RichText::new("Primeira vez com Google ou GitHub? Use \"Criar uma\", aqui embaixo, para ver os termos.")
                    .color(p.text3)
                    .size(12.0),
            );
            ui.add_space(8.0);
        }
        if !f.error.is_empty() {
            message(ui, &f.error, p.danger_ink, p.danger_subtle);
            ui.add_space(10.0);
        } else if !f.good.is_empty() {
            message(ui, &f.good, p.ok_ink, p.ok_subtle);
            ui.add_space(10.0);
        }
        let blocked = !by_key && (d.on_site || (new && d.closed));
        if blocked {
            ui.add_space(10.0);
            if wide(ui, p, "Abrir o site", None, true, true) {
                crate::tools::open_external(&site);
            }
        } else {
            let text = match (idle, new) {
                (false, _) => "Um instante…",
                (_, true) => "Criar conta",
                _ => "Entrar",
            };
            go |= wide(ui, p, text, None, true, idle);
        }
        ui.add_space(14.0);
        ui.vertical_centered(|ui| {
            if by_key {
                if link(ui, p, "Voltar") {
                    f.by_key = false;
                    f.clean();
                }
                return;
            }
            if !again {
                let text = if new {
                    "Já tem conta? Entrar"
                } else {
                    "Ainda não tem conta? Criar uma"
                };
                if link(ui, p, text) {
                    f.new = !new;
                    f.clean();
                }
            }
            if d.email && !new && !site.is_empty() && link(ui, p, "Esqueci a senha") {
                crate::tools::open_external(&format!("{site}/forgot-password"));
            }
            if !again && !site.is_empty() && link(ui, p, "Tenho uma chave") {
                f.by_key = true;
                f.clean();
            }
            ui.add_space(6.0);
            ui.label(
                RichText::new("A senha vai só para o Open World e não fica guardada neste PC.")
                    .color(p.text3)
                    .size(12.0),
            );
        });
        if resend && idle {
            self.account_mail_code();
        } else if go {
            self.account_enter();
        }
        close
    }
}

/// Botao da largura da janela, com a marca de quem faz o login.
fn wide(
    ui: &mut egui::Ui,
    p: &Palette,
    text: &str,
    mark: Option<&str>,
    primary: bool,
    enabled: bool,
) -> bool {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, text));
    let hov = ui
        .ctx()
        .animate_bool_with_time(resp.id, enabled && resp.hovered(), 0.15);
    let alpha = if enabled { 1.0 } else { 0.55 };
    let (fill, ink, edge) = if primary {
        let c = theme::lerp(theme::ACTION, Color32::WHITE, 0.10 * hov);
        (c, Color32::WHITE, c)
    } else {
        let c = theme::lerp(p.raised, p.hover, hov);
        (c, p.text_strong, p.border_strong)
    };
    let edge = if resp.has_focus() { p.primary } else { edge };
    ui.painter().rect(
        r,
        CornerRadius::same(10),
        fill.gamma_multiply(alpha),
        egui::Stroke::new(1.0_f32, edge.gamma_multiply(alpha)),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        r.center(),
        egui::Align2::CENTER_CENTER,
        text,
        theme::strong(14.5),
        ink.gamma_multiply(alpha),
    );
    if let Some(id) = mark {
        let at = Rect::from_center_size(pos2(r.left() + 26.0, r.center().y), vec2(20.0, 20.0));
        let png: Option<(&[u8], Color32)> = match id {
            "google" => Some((include_bytes!("../assets/google.png"), Color32::WHITE)),
            "gitlab" => Some((include_bytes!("../assets/gitlab.png"), Color32::WHITE)),
            // a marca do GitHub e de uma cor so: segue o texto
            "github" => Some((include_bytes!("../assets/github.png"), p.text_strong)),
            _ => None,
        };
        match png {
            Some((png, tint)) => theme::picture(ui, at, id, png, tint),
            None => {
                ui.painter().text(
                    at.center(),
                    egui::Align2::CENTER_CENTER,
                    ic::GLOBE,
                    theme::icon_font(17.0),
                    p.muted,
                );
            }
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn divider(ui: &mut egui::Ui, p: &Palette, text: &str) {
    ui.add_space(4.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), egui::Sense::hover());
    let t = ui
        .painter()
        .layout_no_wrap(text.into(), theme::body(12.5), p.text3);
    let half = t.size().x / 2.0 + 12.0;
    let (c, line) = (r.center(), egui::Stroke::new(1.0_f32, p.panel_border));
    ui.painter().hline(r.left()..=c.x - half, c.y, line);
    ui.painter().hline(c.x + half..=r.right(), c.y, line);
    ui.painter().galley(c - t.size() / 2.0, t, p.text3);
    ui.add_space(8.0);
}

/// Um campo com o nome em cima. Diz se a pessoa apertou Enter nele.
fn labeled(
    ui: &mut egui::Ui,
    p: &Palette,
    label: &str,
    text: &mut String,
    hint: &str,
    secret: bool,
) -> bool {
    let l = ui.label(RichText::new(label).font(theme::strong(13.0)).color(p.text));
    ui.add_space(1.0);
    let r = ui
        .add(
            egui::TextEdit::singleline(text)
                .password(secret)
                .hint_text(hint)
                .margin(Margin::symmetric(12, 11))
                .desired_width(f32::INFINITY),
        )
        .labelled_by(l.id);
    ui.add_space(10.0);
    entered(ui, &r)
}

fn link(ui: &mut egui::Ui, p: &Palette, text: &str) -> bool {
    ui.add(egui::Link::new(
        RichText::new(text).color(p.primary_ink).size(13.5),
    ))
    .clicked()
}

fn message(ui: &mut egui::Ui, text: &str, ink: Color32, fill: Color32) {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(RichText::new(text).color(ink).size(13.0)).wrap());
        });
}

fn entered(ui: &egui::Ui, r: &egui::Response) -> bool {
    r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn enderecos_erros_e_dinheiro() {
        assert!(safe_url("https://a.com") && safe_url("http://localhost:3000"));
        for bad in [
            "http://a.com",
            "http://localhost@a.com",
            "http://localhost.a.com",
            "https://",
            "",
            "ftp://a",
        ] {
            assert!(!safe_url(bad), "{bad}");
        }
        assert!(PANEL.is_empty() || safe_url(PANEL));
        let said = |k: &str| problem(&json!({"message": "traduzida", "message_key": k}), 200);
        assert_eq!(
            said("Username already exists or has been deleted"),
            Problem::Taken
        );
        assert_eq!(said("Outra"), Problem::Said("traduzida".into()));
        let coin = Coin::of(&json!({}));
        assert_eq!(coin.show(750_000), "US$ 1,50");
        assert_eq!(coin.show(4), "< US$ 0,01");
        assert_eq!(coin.show(0), "US$ 0,00");
        let reais = json!({"quota_display_type": "CUSTOM", "custom_currency_symbol": "R$", "custom_currency_exchange_rate": 5.5});
        assert_eq!(Coin::of(&reais).show(500_000), "R$ 5,50");
        assert!(
            chat_error("O servidor respondeu 403: Insufficient user quota".into())
                .contains("acabou")
        );
        assert_eq!(chat_error("rate limit".into()), "rate limit");
    }

    fn none() -> New {
        New {
            email: String::new(),
            code: String::new(),
        }
    }

    /// Um painel de mentira, com as respostas que o New API da de verdade.
    fn fake(status: Value) -> (String, Arc<Mutex<Vec<String>>>) {
        let srv = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}", srv.local_addr().unwrap().port());
        let log = Arc::new(Mutex::new(Vec::new()));
        let seen = log.clone();
        std::thread::spawn(move || {
            let (mut made, mut signed) = (false, false);
            for s in srv.incoming() {
                let mut s = s.unwrap();
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut first = String::new();
                r.read_line(&mut first).unwrap();
                let (mut len, mut auth) = (0, String::new());
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                    let l = h.to_lowercase();
                    if let Some(v) = l.strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap();
                    }
                    if l.starts_with("authorization:") {
                        auth = h[14..].trim().to_string();
                    }
                }
                let mut body = vec![0; len];
                r.read_exact(&mut body).unwrap();
                let b: Value = serde_json::from_slice(&body).unwrap_or_default();
                let path = first.split(' ').take(2).collect::<Vec<_>>().join(" ");
                seen.lock().unwrap().push(path.clone());
                let ok = |d: Value| (200, json!({"success": true, "data": d}));
                let no = |k: &str| {
                    (
                        200,
                        json!({"success": false, "message": "x", "message_key": k}),
                    )
                };
                let (session, key) = (auth == "Bearer entrada", auth == "Bearer sk-abc");
                let (code, v) = match path.as_str() {
                    "GET /api/status" => ok(status.clone()),
                    "POST /api/user/register" if b["username"] == "ana" => {
                        no("Username already exists or has been deleted")
                    }
                    "POST /api/user/register"
                        if status["email_verification"] == true
                            && b["verification_code"] != "123456" =>
                    {
                        no("Verification code is incorrect or has expired")
                    }
                    "POST /api/user/register" => ok(Value::Null),
                    "GET /api/verification?email=davi%40exemplo.com" => ok(Value::Null),
                    "GET /app/logins.json" => (200, json!({"ponte": 1})),
                    "POST /api/oauth/state" => ok(json!({"flow_token": "estado+1"})),
                    "GET /api/oauth/google?code=c1&state=estado%2B1" => ok(
                        json!({"access_token": "entrada", "user": {"username": "google_1", "email": "davi@exemplo.com", "quota": 0}}),
                    ),
                    "POST /api/user/login" if b["password"] != "segredo123" => {
                        no("Username or password is incorrect, or user has been banned")
                    }
                    "POST /api/user/login" => ok(
                        json!({"access_token": "entrada", "user": {"username": b["username"], "quota": 750_000, "used_quota": 250_000}}),
                    ),
                    "GET /api/token/?p=1&page_size=100" if session => ok(json!({"items": if made {
                        json!([{"id": 7, "name": KEY_NAME, "status": 1, "unlimited_quota": true, "expired_time": -1}])
                    } else { json!([]) }})),
                    "POST /api/token/" if session => {
                        made = true;
                        ok(Value::Null)
                    }
                    "POST /api/token/7/key" if session => ok(json!({"key": "abc"})),
                    "GET /v1/models" if key => (
                        200,
                        json!({"object": "list", "data": [{"id": "qwen3-4b"}, {"id": "glm"}]}),
                    ),
                    "GET /api/usage/token/" if key => (
                        200,
                        json!({"code": true, "data": {"user_quota": {"total_available": 500_000, "total_used": 500_000}}}),
                    ),
                    "POST /api/user/topup" if session && b["key"] == "presente" => {
                        ok(json!(1_000_000))
                    }
                    "POST /api/user/topup" if session => {
                        no("Redemption failed, please try again later")
                    }
                    "GET /api/subscription/plans" if session => ok(json!([
                        {"plan": {"id": 2, "title": "Plus", "subtitle": "Todo dia", "price_amount": 1.0, "total_amount": 600_000, "duration_unit": "month", "duration_value": 1, "allow_balance_pay": true}},
                        {"plan": {"id": 3, "title": "Pro", "price_amount": 9.0, "total_amount": 6_000_000, "duration_unit": "month", "duration_value": 1}},
                        {"plan": {"id": 4, "title": "So no site", "price_amount": 1.0, "total_amount": 1, "allow_balance_pay": false}},
                    ])),
                    "GET /api/subscription/self" if session => {
                        ok(json!({"subscriptions": if signed {
                        json!([{"subscription": {"plan_id": 2, "amount_total": 600_000, "amount_used": 100_000, "end_time": chrono::Utc::now().timestamp() + 30 * 86_400}}])
                    } else { json!([]) }}))
                    }
                    "POST /api/subscription/balance/pay" if session => {
                        match b["plan_id"].as_i64() {
                            Some(2) => {
                                signed = true;
                                ok(Value::Null)
                            }
                            Some(5) => continue, // some sem responder
                            Some(3) => no("Insufficient balance"),
                            _ => no("Subscription plan is not enabled"),
                        }
                    }
                    _ => (401, json!({"success": false})),
                };
                let t = v.to_string();
                let _ = write!(s, "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{t}", t.len());
            }
        });
        (url, log)
    }

    #[test]
    fn da_criacao_ao_resgate() {
        let (url, _) = fake(json!({"quota_per_unit": 500_000.0}));
        let wrong = |n, p, new: bool| enter(&url, n, p, new.then(none)).err();
        assert_eq!(wrong("ana", "segredo123", true), Some(Problem::Taken));
        assert_eq!(wrong("davi", "errada", false), Some(Problem::Wrong));

        let e = enter(&url, "davi", "segredo123", Some(none()))
            .ok()
            .unwrap();
        assert_eq!((e.name.as_str(), e.key.as_str()), ("davi", "sk-abc"));
        assert_eq!(e.models, ["glm", "qwen3-4b"]);
        let c = e.credit.unwrap();
        assert_eq!(
            (c.money(c.left), c.money(c.used)),
            ("US$ 1,50".into(), "US$ 0,50".into())
        );

        let s = e.session.unwrap();
        assert_eq!(redeem(&url, &s, " presente "), Ok(1_000_000));
        assert_eq!(redeem(&url, &s, "falso"), Err(Problem::BadCode));

        let k = enter_by_key(&url, "sk-abc").ok().unwrap();
        assert!(k.session.is_none() && k.credit.unwrap().left == 500_000);
        assert!(matches!(enter_by_key(&url, "sk-x"), Err(Problem::Said(_))));
    }

    #[test]
    fn assina_um_plano_com_o_credito() {
        let (url, _) = fake(json!({}));
        let e = enter(&url, "davi", "segredo123", None).ok().unwrap();
        let (s, coin, plans) = (e.session.unwrap(), e.credit.unwrap().coin, e.plans.unwrap());
        assert!(plans.mine.is_empty());
        let names: Vec<_> = plans.sale.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Plus", "Pro"], "so o que da para pagar com credito");
        let plus = &plans.sale[0];
        assert_eq!(
            (plus.price, plus.amount, plus.lasts.as_str()),
            (500_000, 600_000, "1 mês")
        );

        let buy = |id| subscribe(&url, &s, id, &coin);
        assert_eq!(buy(3), Err(Problem::NoCredit));
        assert_eq!(buy(9), Err(Problem::PlanClosed));
        assert_eq!(buy(5), Err(Problem::Unsure), "pode ter valido");
        let mine = buy(2).unwrap().unwrap().mine;
        assert_eq!((mine[0].name.as_str(), mine[0].used), ("Plus", 100_000));
        assert_eq!(mine[0].days(), 30);
        let old = Sub {
            until: 1,
            ..mine[0].clone()
        };
        assert_eq!(old.days(), 0);
    }

    #[test]
    fn o_que_a_tela_mostra() {
        let look = |s: Value| door(&Panel::new(&fake(s).0).unwrap()).unwrap();
        assert_eq!(look(json!({})), Door::default());
        let d = look(
            json!({"github_oauth": true, "email_verification": true, "user_agreement_enabled": true,
            "custom_oauth_providers": [{"slug": "google", "name": "Google"}]}),
        );
        assert_eq!(d.social[0], ("google".to_string(), "Google".to_string()));
        assert_eq!(d.social[1].0, "github");
        assert!(d.email && d.terms && !d.privacy && !d.closed && !d.on_site);

        let (url, log) = fake(json!({"turnstile_check": true}));
        assert_eq!(
            enter(&url, "davi", "segredo123", Some(none())).err(),
            Some(Problem::OnSite)
        );
        assert_eq!(
            *log.lock().unwrap(),
            ["GET /api/status"],
            "a senha nao pode ter saido"
        );
        let (url, _) = fake(json!({"register_enabled": false}));
        assert_eq!(
            enter(&url, "davi", "segredo123", Some(none())).err(),
            Some(Problem::Closed)
        );
    }

    #[test]
    fn conta_nova_com_email() {
        let (url, _) = fake(json!({"email_verification": true}));
        assert_eq!(send_code(&url, "davi@exemplo.com"), Ok(()));
        let new = |code: &str| {
            let n = New {
                email: "davi@exemplo.com".into(),
                code: code.into(),
            };
            enter(&url, "davi@exemplo.com", "segredo123", Some(n))
        };
        assert_eq!(new("000000").err(), Some(Problem::BadMailCode));
        assert!(new(" 123456 ").is_ok());
        for mail in ["davi.santos.donato.comprido@a.com", "@", "é@a.com"] {
            assert!(
                (1..=NAME_MAX).contains(&name_from(mail).chars().count()),
                "{mail}"
            );
        }
    }

    #[test]
    fn login_pelo_navegador() {
        let (url, _) = fake(json!({}));
        // o navegador de mentira: primeiro um estranho bate na porta, depois a volta certa
        let browser = |back: &'static str| {
            move |u: &str| {
                assert!(
                    u.contains("/app/entrar.html?login=google&estado=estado%2B1&porta="),
                    "{u}"
                );
                let port = u.rsplit('=').next().unwrap().to_string();
                std::thread::spawn(move || {
                    let get = |q: &str| {
                        ureq::get(&format!("http://127.0.0.1:{port}/callback?{q}")).call()
                    };
                    assert!(get("code=roubado&state=outro").is_err());
                    let page = get(back).unwrap().into_string().unwrap();
                    assert!(
                        page.contains("Pronto!") || page.contains("cancelado"),
                        "{page}"
                    );
                });
            }
        };
        let on = AtomicBool::new(false);
        let e = enter_social(&url, "google", &on, browser("code=c1&state=estado%2B1"))
            .ok()
            .unwrap();
        assert_eq!(
            (e.name.as_str(), e.key.as_str()),
            ("davi@exemplo.com", "sk-abc")
        );
        let no = enter_social(
            &url,
            "google",
            &on,
            browser("error=access_denied&state=estado%2B1"),
        );
        assert!(matches!(no, Err(Problem::Said(t)) if t.contains("cancelado")));
        let off = AtomicBool::new(true);
        assert!(
            enter_social(&url, "google", &off, |_| {}).is_err(),
            "cancelar tem que parar de esperar"
        );
    }

    /// Com um painel de verdade: OPEN_WORLD_PANEL=http://localhost:PORTA cargo test painel_de_verdade -- --ignored
    #[test]
    #[ignore]
    fn painel_de_verdade() {
        let url = panel();
        assert!(!url.is_empty(), "defina OPEN_WORLD_PANEL");
        let name = format!("t{}", chrono::Utc::now().timestamp_millis());
        assert_eq!(
            enter(&url, &name, "senha-de-teste-1", None).err(),
            Some(Problem::Wrong)
        );
        let e = enter(&url, &name, "senha-de-teste-1", Some(none()))
            .unwrap_or_else(|p| panic!("{p:?}"));
        assert_eq!(e.name, name);
        let again =
            enter(&url, &name, "senha-de-teste-1", None).unwrap_or_else(|p| panic!("{p:?}"));
        assert_eq!(again.key, e.key, "a mesma chave na segunda vez");
        assert_eq!(
            enter(&url, &name, "senha-de-teste-1", Some(none())).err(),
            Some(Problem::Taken)
        );
        let k = enter_by_key(&url, &e.key).unwrap_or_else(|p| panic!("{p:?}"));
        assert_eq!(k.models, e.models);
        assert!(e.plans.is_some(), "o painel nao mostrou os planos");
        println!("Planos: {:?}", e.plans);
        println!(
            "IAs: {:?} credito: {:?} chave lida: {:?}",
            e.models, e.credit, k.credit
        );
        println!(
            "codigo: {:?}",
            redeem(
                &url,
                &e.session.unwrap(),
                "00000000000000000000000000000000"
            )
        );
        let Some(m) = e.models.first() else { return };
        let mut out = Vec::new();
        let req = crate::llm::ChatRequest {
            base_url: format!("{url}/v1"),
            model: m.clone(),
            system: "Responda curto.".into(),
            messages: vec![crate::llm::ChatMsg::new("user", "Diga oi.")],
            extra: None,
            api_key: e.key,
        };
        crate::llm::stream_chat(req, Default::default(), |ev| match ev {
            crate::llm::LlmEvent::Error(e) => out.push(format!("ERRO {}", chat_error(e))),
            crate::llm::LlmEvent::Delta(t) => out.push(t),
            _ => {}
        });
        println!("conversa: {}", out.join(""));
    }

    /// Uma compra inteira num painel de teste: conta nova, codigo, plano, conversa e o
    /// limite descendo. Pede OPEN_WORLD_PANEL, OPEN_WORLD_CODIGO (no valor do Plus) e um plano Plus.
    #[test]
    #[ignore]
    fn compra_de_verdade() {
        let (url, code) = (
            panel(),
            std::env::var("OPEN_WORLD_CODIGO").expect("OPEN_WORLD_CODIGO"),
        );
        let name = format!("t{}", chrono::Utc::now().timestamp_millis());
        let e = enter(&url, &name, "senha-de-teste-1", Some(none()))
            .unwrap_or_else(|p| panic!("{p:?}"));
        let (session, coin) = (e.session.unwrap(), e.credit.unwrap().coin);
        let plans = e.plans.unwrap();
        println!("planos: {:?}", plans.sale);
        let plus = plans
            .sale
            .iter()
            .find(|p| p.name == "Plus")
            .expect("sem o plano Plus");
        assert_eq!(
            subscribe(&url, &session, plus.id, &coin).err(),
            Some(Problem::NoCredit)
        );

        let added = redeem(&url, &session, &code).unwrap_or_else(|p| panic!("{p:?}"));
        println!("codigo: {}", coin.show(added));
        assert!(
            redeem(&url, &session, &code).is_err(),
            "o mesmo codigo valeu duas vezes"
        );
        let mine = subscribe(&url, &session, plus.id, &coin).unwrap_or_else(|p| panic!("{p:?}"));
        println!("assinado: {:?}", mine.unwrap().mine);
        let p = Panel::new(&url).unwrap();
        let wallet = p.credit(&e.key).unwrap().left;
        println!("credito depois: {}", coin.show(wallet));
        assert!(wallet < added && wallet >= 0);

        let mut out = String::new();
        let req = crate::llm::ChatRequest {
            base_url: format!("{url}/v1"),
            model: e.models[0].clone(),
            system: "Responda curto.".into(),
            messages: vec![crate::llm::ChatMsg::new("user", "Diga oi.")],
            extra: None,
            api_key: e.key.clone(),
        };
        crate::llm::stream_chat(req, Default::default(), |ev| match ev {
            crate::llm::LlmEvent::Error(e) => panic!("{}", chat_error(e)),
            crate::llm::LlmEvent::Delta(t) => out.push_str(&t),
            _ => {}
        });
        println!("conversa: {out}");
        // o painel acerta a conta logo depois da resposta
        std::thread::sleep(Duration::from_secs(3));
        let sub = p.plans(&session.token, &coin).unwrap().mine.remove(0);
        println!(
            "plano: usou {} de {}, {} dias",
            coin.show(sub.used),
            coin.show(sub.amount),
            sub.days()
        );
        assert!(sub.used > 0, "a conversa nao saiu do plano");
        assert_eq!(
            p.credit(&e.key).unwrap().left,
            wallet,
            "a conversa saiu do credito"
        );
    }

    /// O login do navegador com um servidor de verdade: escreve o endereco em
    /// OPEN_WORLD_ENDERECO e espera alguem abrir.
    #[test]
    #[ignore]
    fn navegador_de_verdade() {
        let file = std::env::var("OPEN_WORLD_ENDERECO").expect("OPEN_WORLD_ENDERECO");
        let on = AtomicBool::new(false);
        let e = enter_social(&panel(), "google", &on, |u| {
            std::fs::write(&file, u).unwrap()
        })
        .unwrap_or_else(|p| panic!("{p:?}"));
        println!("entrou: {} {:?} {:?}", e.name, e.models, e.credit);
    }

    /// Conta com e-mail num servidor que manda as cartas para um Mailpit (OPEN_WORLD_CORREIO).
    #[test]
    #[ignore]
    fn email_de_verdade() {
        let (url, box_) = (
            panel(),
            std::env::var("OPEN_WORLD_CORREIO").expect("OPEN_WORLD_CORREIO"),
        );
        let mail = format!("t{}@exemplo.com", chrono::Utc::now().timestamp_millis());
        assert_eq!(send_code(&url, &mail), Ok(()));
        let mut code = String::new();
        for _ in 0..50 {
            std::thread::sleep(Duration::from_millis(200));
            let v: Value = ureq::get(&format!("{box_}/api/v1/search?query=to:{mail}"))
                .call()
                .unwrap()
                .into_json()
                .unwrap();
            let text = v["messages"][0]["Snippet"]
                .as_str()
                .unwrap_or("")
                .to_string();
            println!("{text}");
            if let Some(c) = text
                .split(|c: char| !c.is_ascii_alphanumeric())
                .find(|w| w.len() == 6 && w.chars().any(|c| c.is_ascii_digit()))
            {
                code = c.into();
                break;
            }
        }
        let new = |code: &str| {
            let n = New {
                email: mail.clone(),
                code: code.into(),
            };
            enter(&url, &mail, "senha-de-teste-1", Some(n))
        };
        assert_eq!(new("errado").err(), Some(Problem::BadMailCode));
        let e = new(&code).unwrap_or_else(|p| panic!("{p:?}"));
        assert_eq!(e.name, mail);
        let again =
            enter(&url, &mail, "senha-de-teste-1", None).unwrap_or_else(|p| panic!("{p:?}"));
        assert_eq!(again.key, e.key, "entrar com o e-mail da na mesma conta");
    }
}
