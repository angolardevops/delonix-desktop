//! Um nó falso de conformidade: serve `delonix.node.v1` em HTTP/JSON sobre um
//! socket Unix, **com estado**.
//!
//! **Para que serve, e o que é que isto prova que mais nada prova.** Os testes
//! do `NodeClient` cobrem hoje a construção das rotas (concatenar strings) e a
//! leitura de uma lista de snapshots. O que NÃO têm é ninguém a exercitar o
//! transporte: o pedido HTTP que o cliente escreve, o `split_http` que lê a
//! resposta, o estado não-2xx a virar `CoreError::Http` com o problema RFC 9457
//! anexado, uma resposta truncada a virar `CoreError::Protocol`. Contra este
//! falso, é o cliente REAL que corre, sobre um socket REAL.
//!
//! **O estado é o que permite medir COMPORTAMENTO e não só o fio.** Enquanto as
//! respostas eram enlatadas, uma paragem devolvia sempre a mesma operação e a
//! VM continuava a correr: dava para provar que o cliente lê um 404 ou uma
//! resposta truncada, e não dava para provar nada sobre uma mutação. Agora uma
//! paragem cria uma operação, a operação assenta, e só então a fase muda — que
//! é o modelo do motor, onde uma mutação responde com uma `Operation` e o
//! trabalho acontece depois. A máquina de estados está no `state`, sem socket à
//! vista, e os casos provam-se lá como dados.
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

//! **O HTTP não está preso a um transporte**, e isso é o que permite medir
//! conformidade no Windows. O `cfg(unix)` estava na RAIZ deste crate — desde
//! que o falso só servia um socket Unix — e com ele o crate inteiro deixava de
//! existir no Windows, que é precisamente a plataforma onde o `tcp://` com TLS
//! mútuo é o ÚNICO caminho para um nó. Agora só as partes do socket Unix o
//! carregam; o `serve_one` e o `state` são portáveis, e o listener TCP+TLS
//! entra com a feature `tls`.

mod state;

#[cfg(feature = "tls")]
mod tls;

pub use state::{Reply, State};

#[cfg(feature = "tls")]
pub use tls::{serve_tls, TlsRunning};

use std::io::{BufRead, BufReader, Read, Write};

/// Um nó falso a correr num socket Unix. Pára e limpa o socket quando é largado.
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(unix)]
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(unix)]
use std::sync::Arc;

#[cfg(unix)]
pub struct Running {
    socket: PathBuf,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[cfg(unix)]
impl Running {
    /// O caminho do socket, para dar ao `NodeClient`.
    pub fn socket(&self) -> &Path {
        &self.socket
    }
}

#[cfg(unix)]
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
#[cfg(unix)]
pub fn serve() -> std::io::Result<Running> {
    let socket = socket_dir().join(format!(
        "dlx-fake-{}-{}.sock",
        std::process::id(),
        next_id()
    ));
    serve_at(socket)
}

/// Põe o falso a servir num caminho concreto.
#[cfg(unix)]
pub fn serve_at(socket: PathBuf) -> std::io::Result<Running> {
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket)?;
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let thread = std::thread::spawn(move || {
        // O estado vive AQUI, nesta thread, e não atrás de um `Mutex`: o falso
        // serve uma ligação de cada vez, por isso não há nada a partilhar.
        let mut state = State::new();
        for conn in listener.incoming() {
            if flag.load(Ordering::SeqCst) {
                break;
            }
            if let Ok(mut s) = conn {
                let _ = serve_one(&mut s, &mut state);
                // O cliente lê até EOF: sem isto fica à espera.
                let _ = s.shutdown(std::net::Shutdown::Write);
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
#[cfg(unix)]
fn socket_dir() -> PathBuf {
    PathBuf::from("/tmp")
}

#[cfg(unix)]
fn next_id() -> u64 {
    use std::sync::atomic::AtomicU64;
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Ordering::SeqCst)
}

/// Lê um pedido e escreve a resposta. Uma por ligação (`Connection: close`),
/// que é exactamente o que o cliente faz.
///
/// Genérico no canal de propósito: o mesmo HTTP serve o socket Unix e o
/// TCP+TLS, e duas cópias deste diálogo seriam duas cópias a divergir. Quem
/// FECHA o lado de escrita é o transporte, porque cada um fecha à sua maneira
/// — e fechar é obrigatório: o cliente lê até EOF.
pub fn serve_one(stream: &mut (impl Read + Write), state: &mut State) -> std::io::Result<()> {
    let (method, path) = {
        // O leitor empresta o canal, por isso vive num bloco: escrever a
        // resposta precisa dele outra vez.
        let mut reader = BufReader::new(&mut *stream);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let mut parts = line.split_whitespace();
        let method = parts.next().unwrap_or("").to_string();
        let path = parts.next().unwrap_or("").to_string();

        // Cabeçalhos, até à linha em branco. O corpo é lido e deitado fora: o
        // que este falso responde não depende dele, mas tem de o CONSUMIR,
        // senão o cliente fica a escrever para um buffer que ninguém esvazia.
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
        (method, path)
    };

    let Reply {
        status,
        body,
        location,
    } = state.respond(&method, &path);
    let reason = match status {
        200 => "OK",
        202 => "Accepted",
        404 => "Not Found",
        409 => "Conflict",
        _ => "Status",
    };
    let ctype = if (200..300).contains(&status) {
        "application/json"
    } else {
        "application/problem+json"
    };
    // O `Location` só sai quando há operação a acompanhar — um 202 sem ele é
    // um 202 que não diz onde.
    let sitio = location
        .map(|l| format!("Location: {l}\r\n"))
        .unwrap_or_default();
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {ctype}\r\n{sitio}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    stream.flush()
}
