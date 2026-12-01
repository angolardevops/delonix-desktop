//! Um nó falso de conformidade: serve `delonix.node.v1` em HTTP/JSON sobre um
//! socket Unix, com respostas enlatadas.
//!
//! **Para que serve, e o que é que isto prova que mais nada prova.** Os testes
//! do `NodeClient` cobrem hoje a construção das rotas (concatenar strings) e a
//! leitura de uma lista de snapshots. O que NÃO têm é ninguém a exercitar o
//! transporte: o pedido HTTP que o cliente escreve, o `split_http` que lê a
//! resposta, o estado não-2xx a virar `CoreError::Http` com o problema RFC 9457
//! anexado, uma resposta truncada a virar `CoreError::Protocol`. Contra este
//! falso, é o cliente REAL que corre, sobre um socket REAL.
//!
//! **O que isto NÃO prova, e a distinção é a de sempre:** como um motor a sério
//! se comporta. As respostas aqui foram escritas à mão a partir da mesma
//! leitura do contrato que fez o cliente; os dois concordarem é consistência,
//! não evidência. Validar contra um nó Delonix continua a ser preciso.
//!
//! **Os nomes dos campos são os do proto, em snake_case** — `api_version`,
//! `virtual_machines`, `ip_addresses` — e não camelCase. É o que o motor
//! emite: o servidor do contrato constrói o JSON com
//! `preserve_proto_field_names()` e o OpenAPI publicado é gerado com
//! `naming=proto`. Escrever camelCase aqui seria pior do que errado, seria
//! INVISÍVEL: todos os campos do modelo têm `#[serde(default)]`, por isso uma
//! resposta em camelCase é lida como uma estrutura toda vazia, sem erro
//! nenhum. Foi o que a primeira versão deste ficheiro fez.
//!
//! Não depende do `delonix-desktop-core` de propósito: se usasse os tipos dele
//! para gerar as respostas, um teste contra isto provava que o cliente concorda
//! consigo próprio.

#![cfg(unix)]

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Um nó falso a correr. Pára e limpa o socket quando é largado.
pub struct Running {
    socket: PathBuf,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Running {
    /// O caminho do socket, para dar ao `NodeClient`.
    pub fn socket(&self) -> &Path {
        &self.socket
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Uma ligação de cortesia para o `accept` acordar e ver a bandeira.
        let _ = UnixStream::connect(&self.socket);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        let _ = std::fs::remove_file(&self.socket);
    }
}

/// Põe o falso a servir num socket só deste processo.
///
/// O caminho vai para `/tmp` e não para o `TMPDIR`: o `sun_path` de um socket
/// Unix tem 104 bytes, e o directório temporário de uma sessão já costuma
/// passar isso sozinho.
pub fn serve() -> std::io::Result<Running> {
    let socket = socket_dir().join(format!(
        "dlx-fake-{}-{}.sock",
        std::process::id(),
        next_id()
    ));
    serve_at(socket)
}

/// Põe o falso a servir num caminho concreto.
pub fn serve_at(socket: PathBuf) -> std::io::Result<Running> {
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket)?;
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let thread = std::thread::spawn(move || {
        for conn in listener.incoming() {
            if flag.load(Ordering::SeqCst) {
                break;
            }
            if let Ok(mut s) = conn {
                let _ = handle(&mut s);
            }
        }
    });
    Ok(Running {
        socket,
        stop,
        thread: Some(thread),
    })
}

/// Onde pôr o socket.
///
/// `/tmp` e não o `TMPDIR`: o `sun_path` de um socket Unix tem 104 bytes neste
/// sistema, e o directório temporário de uma sessão passa isso sozinho com
/// facilidade — o `bind` falha com "invalid argument", que não diz porquê.
fn socket_dir() -> PathBuf {
    PathBuf::from("/tmp")
}

fn next_id() -> u64 {
    use std::sync::atomic::AtomicU64;
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Ordering::SeqCst)
}

/// Lê um pedido e escreve a resposta. Uma por ligação (`Connection: close`),
/// que é exactamente o que o cliente faz.
fn handle(stream: &mut UnixStream) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();

    // Cabeçalhos, até à linha em branco. O corpo é lido e deitado fora: o que
    // este falso responde não depende dele, mas tem de o CONSUMIR, senão o
    // cliente fica a escrever para um buffer que ninguém esvazia.
    let mut len = 0usize;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h)? == 0 || h == "\r\n" || h == "\n" {
            break;
        }
        if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    if len > 0 {
        let mut body = vec![0u8; len];
        reader.read_exact(&mut body)?;
    }

    let (status, body) = respond(&method, &path);
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        409 => "Conflict",
        _ => "Status",
    };
    let (ctype, payload) = if (200..300).contains(&status) {
        ("application/json", body)
    } else {
        ("application/problem+json", body)
    };
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    )?;
    stream.flush()?;
    stream.shutdown(std::net::Shutdown::Write)
}

/// A tabela de respostas. Uma linha por forma que o cliente tem de saber ler.
pub fn respond(method: &str, path: &str) -> (u16, &'static str) {
    match (method, path) {
        ("GET", "/v1") => (
            200,
            r#"{"api_version":"delonix.node.v1","links":[{"rel":"virtualmachines","href":"/v1/namespaces/default/virtualmachines","method":"GET"}]}"#,
        ),
        ("GET", "/v1/node") => (
            200,
            r#"{"arch":"aarch64","rootless":true,"cgroup_driver":"cgroupfs","engine_version":"0.0-fake","hostname":"fake-node.invalid","supported_workload_types":["container","vm"]}"#,
        ),
        ("GET", "/v1/namespaces/default/virtualmachines") => (
            200,
            r#"{"virtual_machines":[{"meta":{"name":"web","namespace":"default"},"status":{"phase":"VIRTUAL_MACHINE_PHASE_RUNNING","ip_addresses":["10.210.0.12"]}},{"meta":{"name":"db","namespace":"default"},"status":{"phase":"VIRTUAL_MACHINE_PHASE_STOPPED"}}]}"#,
        ),
        ("GET", "/v1/namespaces/default/virtualmachines/web") => (
            200,
            r#"{"meta":{"name":"web","namespace":"default"},"status":{"phase":"VIRTUAL_MACHINE_PHASE_RUNNING","ip_addresses":["10.210.0.12"],"ip_predicted":false}}"#,
        ),
        ("POST", "/v1/namespaces/default/virtualmachines/web:start") => (
            200,
            r#"{"id":"op-fake-0001","state":"SUCCEEDED","target":"web","verb":"start"}"#,
        ),
        // O caso que importa tanto como o feliz: o nó a dizer que não existe,
        // no formato RFC 9457 que o cliente promete anexar ao erro.
        ("GET", "/v1/namespaces/default/virtualmachines/fantasma") => (
            404,
            r#"{"type":"about:blank","title":"Not Found","status":404,"detail":"no such virtualmachine: fantasma"}"#,
        ),
        ("POST", "/v1/namespaces/default/virtualmachines") => (
            409,
            r#"{"type":"about:blank","title":"Conflict","status":409,"detail":"virtualmachine web already exists"}"#,
        ),
        // Resposta sem corpo nenhum atrás do estado: o cliente tem de a ler
        // como protocolo partido, não como lista vazia.
        ("GET", "/v1/truncado") => (200, ""),
        _ => (
            404,
            r#"{"type":"about:blank","title":"Not Found","status":404,"detail":"o no falso nao serve esta rota"}"#,
        ),
    }
}
