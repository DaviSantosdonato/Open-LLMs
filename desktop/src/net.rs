//! Pedidos para a internet. Alem dos certificados que vem no app, valem os do
//! sistema: antivirus e redes de empresa que inspecionam a internet poem o
//! deles la, e sem isso toda pagina falharia. Vale tambem o proxy do ambiente
//! (HTTPS_PROXY). O do ureq 2 escreve o endereco inteiro no pedido mesmo dentro
//! do tunel, e sites como o DuckDuckGo recusam; por isso o tunel e feito aqui.
use base64::Engine;
use std::io::{Error, Read, Write};
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::{Arc, OnceLock};

fn tls() -> Arc<rustls::ClientConfig> {
    static TLS: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    TLS.get_or_init(|| {
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
        // o mesmo que o ureq usa
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let cfg = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("o ring tem TLS 1.2 e 1.3")
            .with_root_certificates(roots)
            .with_no_client_auth();
        Arc::new(cfg)
    })
    .clone()
}

/// O proxy do ambiente: o endereco e a linha de acesso, se ele pede uma.
struct Proxy {
    addr: Vec<SocketAddr>,
    auth: String,
    skip: Vec<String>,
}

/// Separa "http://nome:senha@servidor:porta" em servidor e acesso.
fn parse_proxy(url: &str) -> Option<(String, String)> {
    let rest = match url.trim().split_once("://") {
        Some(("http", r)) => r,
        Some(_) => return None,
        None => url.trim(),
    };
    let rest = rest.split('/').next().unwrap_or("");
    let (user, host) = rest.rsplit_once('@').unwrap_or(("", rest));
    if host.is_empty() {
        return None;
    }
    let host = match host.rsplit_once(':') {
        Some(_) => host.to_string(),
        None => format!("{host}:80"),
    };
    let auth = if user.is_empty() {
        String::new()
    } else {
        let b = base64::engine::general_purpose::STANDARD.encode(user);
        format!("Proxy-Authorization: Basic {b}\r\n")
    };
    Some((host, auth))
}

fn proxy() -> Option<&'static Proxy> {
    static PROXY: OnceLock<Option<Proxy>> = OnceLock::new();
    let var = |names: &[&str]| {
        names
            .iter()
            .find_map(|n| std::env::var(n).ok().filter(|v| !v.trim().is_empty()))
    };
    PROXY
        .get_or_init(|| {
            let (host, auth) = parse_proxy(&var(&["HTTPS_PROXY", "https_proxy"])?)?;
            Some(Proxy {
                addr: host.to_socket_addrs().ok()?.collect(),
                auth,
                skip: var(&["NO_PROXY", "no_proxy"])
                    .unwrap_or_default()
                    .split(',')
                    .map(|x| x.trim().trim_start_matches(['*', '.']).to_string())
                    .filter(|x| !x.is_empty())
                    .collect(),
            })
        })
        .as_ref()
}

/// So https na porta normal vai pelo proxy; o que e deste PC, nunca.
fn through(netloc: &str, skip: &[String]) -> bool {
    let Some(host) = netloc.strip_suffix(":443") else {
        return false;
    };
    let local = host == "localhost" || host.starts_with("127.") || host == "[::1]";
    !local
        && !skip
            .iter()
            .any(|s| host == s || host.ends_with(&format!(".{s}")))
}

fn resolve(netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
    match proxy() {
        Some(p) if through(netloc, &p.skip) => Ok(p.addr.clone()),
        _ => netloc.to_socket_addrs().map(Iterator::collect),
    }
}

struct Tunnel(Arc<rustls::ClientConfig>);

impl ureq::TlsConnector for Tunnel {
    fn connect(
        &self,
        host: &str,
        mut io: Box<dyn ureq::ReadWrite>,
    ) -> Result<Box<dyn ureq::ReadWrite>, ureq::Error> {
        if let Some(p) = proxy() {
            let peer = io.socket().and_then(|s| s.peer_addr().ok());
            if peer.is_some_and(|a| p.addr.contains(&a)) {
                open_tunnel(&mut io, host, &p.auth)?;
            }
        }
        self.0.connect(host, io)
    }
}

fn open_tunnel<T: Read + Write>(io: &mut T, host: &str, auth: &str) -> std::io::Result<()> {
    let ask = format!("CONNECT {host}:443 HTTP/1.1\r\nHost: {host}:443\r\n{auth}\r\n");
    io.write_all(ask.as_bytes())?;
    io.flush()?;
    // um byte por vez: o que vem depois da resposta ja e do site
    let (mut head, mut b) = (Vec::new(), [0u8]);
    while !head.ends_with(b"\r\n\r\n") && head.len() < 16 << 10 {
        io.read_exact(&mut b)?;
        head.push(b[0]);
    }
    let head = String::from_utf8_lossy(&head);
    let line = head.lines().next().unwrap_or("");
    if line.split(' ').nth(1).is_some_and(|c| c.starts_with('2')) {
        return Ok(());
    }
    Err(Error::other(format!("o proxy da rede recusou: {line}")))
}

/// Para qualquer endereco: da internet ou deste PC.
pub fn web() -> ureq::AgentBuilder {
    ureq::AgentBuilder::new()
        .tls_connector(Arc::new(Tunnel(tls())))
        .resolver(resolve)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_da_rede() {
        let (h, a) = parse_proxy("http://ana:x@rede:3128/").unwrap();
        assert_eq!(
            (h.as_str(), a.contains("Basic YW5hOng=")),
            ("rede:3128", true)
        );
        assert_eq!(parse_proxy("rede").unwrap().0, "rede:80");
        assert!(parse_proxy("socks5://rede:1").is_none());
        let skip = ["empresa.com".to_string()];
        assert!(through("site.com:443", &skip));
        for direct in [
            "localhost:443",
            "127.0.0.1:443",
            "a.empresa.com:443",
            "site.com:80",
            "127.0.0.1:11435",
        ] {
            assert!(!through(direct, &skip), "{direct}");
        }
    }

    #[test]
    fn tunel_do_proxy() {
        for (answer, ok) in [
            ("200 OK", true),
            ("407 Proxy Authentication Required", false),
        ] {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let a = l.local_addr().unwrap();
            let t = std::thread::spawn(move || {
                let (mut c, _) = l.accept().unwrap();
                let mut buf = [0u8; 500];
                let n = c.read(&mut buf).unwrap();
                write!(c, "HTTP/1.1 {answer}\r\n\r\nsite").unwrap();
                String::from_utf8_lossy(&buf[..n]).to_string()
            });
            let mut c = std::net::TcpStream::connect(a).unwrap();
            assert_eq!(open_tunnel(&mut c, "site.com", "").is_ok(), ok);
            assert!(t
                .join()
                .unwrap()
                .starts_with("CONNECT site.com:443 HTTP/1.1\r\n"));
            let mut rest = String::new();
            c.read_to_string(&mut rest).unwrap();
            assert_eq!(rest, "site", "o que é do site fica para o site");
        }
    }
}
