//! O nó falso a servir **TCP com TLS mútuo**, que é o transporte do ADR-0096 e
//! o único caminho que um Windows tem para um nó.
//!
//! Serve o MESMO HTTP que o socket Unix — o `serve_one` do `lib.rs` — e a mesma
//! máquina de estados. Duas cópias do diálogo seriam duas cópias a divergir, e
//! o que muda de um transporte para o outro é só como se liga e como se fecha.
//!
//! **Mútuo e não opcional.** O verificador de clientes é construído a partir da
//! CA que o chamador der, e um cliente sem certificado ou com um certificado de
//! outra CA é recusado no handshake. Um falso que servisse TCP em texto simples
//! — ou que aceitasse qualquer cliente — seria um nó sem autenticação nenhuma
//! na rede em que a máquina estiver, e é por isso que isto não tem um modo
//! «sem verificação».
//!
//! **As duas CAs são DUAS**, e trocá-las é o engano que o `TlsMaterial` do
//! cliente avisa em comentário: a CA do NÓ assina o servidor e é a que o
//! cliente afixa; a CA de CLIENTES assina o operador e é a que o servidor
//! verifica. Esta função recebe a segunda, e o certificado do servidor vem
//! assinado pela primeira.
//!
//! Liga-se a `127.0.0.1` numa porta que o sistema escolhe, para dois testes em
//! paralelo nunca disputarem a mesma.

use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::{serve_one, State};

/// Um nó falso a servir TLS. Pára quando é largado.
///
/// `Debug` porque é um tipo público e porque um teste que espera o ERRO de
/// `serve_tls` precisa dele no lado `Ok`. Não carrega nada de secreto: os
/// certificados e a chave ficam dentro da configuração do rustls, nunca aqui.
#[derive(Debug)]
pub struct TlsRunning {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl TlsRunning {
    /// O endereço onde está, para compor o `tcp://host:porta`.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// A porta que o sistema escolheu.
    pub fn port(&self) -> u16 {
        self.addr.port()
    }
}

impl Drop for TlsRunning {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Uma ligação de cortesia para o `accept` acordar e ver a bandeira.
        let _ = TcpStream::connect(self.addr);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn erro(detalhe: impl std::fmt::Display) -> std::io::Error {
    std::io::Error::other(detalhe.to_string())
}

/// Põe o falso a servir TLS mútuo numa porta do sistema.
///
/// - `cadeia_pem` / `chave_pem`: o par do SERVIDOR, assinado pela CA do nó.
/// - `ca_de_clientes_pem`: a CA contra a qual os certificados de cliente são
///   verificados. Sem certificados lá dentro é um erro, e não um servidor que
///   aceita todos — a mesma decisão fail-closed que o `tls_config` do cliente
///   toma para a CA do nó.
pub fn serve_tls(
    cadeia_pem: &[u8],
    chave_pem: &[u8],
    ca_de_clientes_pem: &[u8],
) -> std::io::Result<TlsRunning> {
    let cadeia: std::result::Result<Vec<_>, _> =
        rustls_pemfile::certs(&mut &cadeia_pem[..]).collect();
    let cadeia = cadeia.map_err(erro)?;
    if cadeia.is_empty() {
        return Err(erro("o par do servidor não traz nenhum certificado"));
    }
    let chave = rustls_pemfile::private_key(&mut &chave_pem[..])
        .map_err(erro)?
        .ok_or_else(|| erro("o par do servidor não traz nenhuma chave privada"))?;

    let mut raizes = rustls::RootCertStore::empty();
    let mut quantas = 0usize;
    for c in rustls_pemfile::certs(&mut &ca_de_clientes_pem[..]) {
        raizes.add(c.map_err(erro)?).map_err(erro)?;
        quantas += 1;
    }
    if quantas == 0 {
        return Err(erro(
            "a CA de clientes não traz nenhum certificado — sem ela, qualquer cliente serviria",
        ));
    }

    let verificador = rustls::server::WebPkiClientVerifier::builder(Arc::new(raizes))
        .build()
        .map_err(erro)?;
    let config = Arc::new(
        rustls::ServerConfig::builder()
            .with_client_cert_verifier(verificador)
            .with_single_cert(cadeia, chave)
            .map_err(erro)?,
    );

    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let addr = listener.local_addr()?;
    let stop = Arc::new(AtomicBool::new(false));
    let bandeira = stop.clone();

    let thread = std::thread::spawn(move || {
        // O estado vive nesta thread, como no caminho Unix: uma ligação de cada
        // vez, nada a partilhar.
        let mut state = State::new();
        for conn in listener.incoming() {
            if bandeira.load(Ordering::SeqCst) {
                break;
            }
            let Ok(sock) = conn else { continue };
            let Ok(sessao) = rustls::ServerConnection::new(config.clone()) else {
                continue;
            };
            let mut canal = rustls::StreamOwned::new(sessao, sock);
            // O handshake acontece na primeira leitura: um cliente sem
            // certificado, ou com um de outra CA, morre AQUI, e o `serve_one`
            // devolve erro sem nunca ter visto um pedido. É o que se quer.
            if serve_one(&mut canal, &mut state).is_ok() {
                // O cliente lê até EOF, por isso fechar não é cortesia.
                canal.conn.send_close_notify();
                let _ = canal.flush();
            }
            let _ = canal.sock.shutdown(std::net::Shutdown::Write);
        }
    });

    Ok(TlsRunning {
        addr,
        stop,
        thread: Some(thread),
    })
}
