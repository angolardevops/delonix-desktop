//! Cliente gRPC (tonic) do contrato `delonix.node.v1` sobre o **socket Unix**
//! local do node-api, para os STREAMS do ContainerService: Logs, Exec e Stats.
//!
//! Porquê um transporte à parte do `NodeClient` do core? O core é HTTP/1.1
//! síncrono — perfeito para as leituras unárias e o lifecycle (resposta JSON
//! curta, `Connection: close`). O streaming (logs ao vivo, exec bidirecional)
//! precisa de HTTP/2 multiplexado: é isso que o tonic dá. O endereço é o MESMO
//! que o core resolve (`NodeClient::from_env().transport()`), para que o gRPC e
//! o REST falem sempre com o mesmo nó — incluindo quando esse nó é remoto.
//!
//! Dois transportes, como no core: socket Unix (com o `SO_PEERCRED` do servidor
//! contra o uid chamador) ou `tcp://` com **TLS mútuo** (ADR-0096 do motor,
//! Accepted em 2026-11-19 — posterior à ADR-0010 que este ficheiro citava, e
//! que a reabriu). Texto simples em TCP não é oferecido aqui nem servido lá.

use delonix_desktop_core::Transport;

/// Cliente gRPC gerado do subconjunto de `delonix.node.v1` (ver `proto/`).
///
/// O `allow` é do código GERADO, e não de código deste repositório: cada método
/// do cliente devolve `Result<_, tonic::Status>`, e o `tonic::Status` tem 176
/// bytes. O `clippy::result_large_err` da 1.100 marca os quatro métodos de
/// stream por isso, num ficheiro que o `tonic-build` escreve no `OUT_DIR` e
/// reescreve a cada build — não há nada aqui para tornar menor, e o tamanho é
/// do tonic. A sugestão do próprio lint (`Box<tonic::Status>`) mudaria a
/// assinatura que o tonic gera, que não é nossa para mudar.
///
/// Está no módulo e não no crate de propósito: assim um `Err` grande escrito
/// POR NÓS, em qualquer outro sítio, continua a ser apanhado.
#[allow(clippy::result_large_err)]
pub mod pb {
    tonic::include_proto!("delonix.node.v1");
}

/// O nó, pela MESMA resolução do core (`NodeClient::from_env`), para que o
/// gRPC e o REST nunca falem com nós diferentes.
fn node_transport() -> Transport {
    delonix_desktop_core::NodeClient::from_env()
        .transport()
        .clone()
}

/// Abre um canal gRPC (tonic) até ao nó, pelo transporte configurado.
async fn grpc_channel() -> Result<tonic::transport::Channel, String> {
    match node_transport() {
        Transport::Unix(path) => grpc_over_unix(path).await,
        Transport::Tcp { host, port, tls } => grpc_over_tls(&host, port, &tls).await,
    }
}

/// Socket Unix. O URI é só um placeholder — o conector ignora-o e liga sempre
/// ao socket local.
#[cfg(unix)]
async fn grpc_over_unix(path: std::path::PathBuf) -> Result<tonic::transport::Channel, String> {
    use hyper_util::rt::TokioIo;
    use tokio::net::UnixStream;
    use tonic::transport::{Endpoint, Uri};
    use tower::service_fn;

    Endpoint::try_from("http://localhost")
        .map_err(|e| e.to_string())?
        .connect_with_connector(service_fn(move |_: Uri| {
            let path = path.clone();
            async move {
                let s = UnixStream::connect(path).await?;
                Ok::<_, std::io::Error>(TokioIo::new(s))
            }
        }))
        .await
        .map_err(|e| format!("não liga ao node-api (gRPC): {e}"))
}

/// O Windows não tem sockets Unix: o caminho que existe para ele é o `tcp://`,
/// e a mensagem di-lo em vez de deixar quem lê à procura de um socket.
#[cfg(not(unix))]
async fn grpc_over_unix(path: std::path::PathBuf) -> Result<tonic::transport::Channel, String> {
    Err(format!(
        "esta plataforma não tem sockets Unix ({}) — use DELONIX_NODE_API_ADDR=tcp://host:porta com TLS mútuo",
        path.display()
    ))
}

/// TCP com TLS mútuo: afixa a CA do nó e apresenta o nosso par.
///
/// Fail-closed em cada ficheiro, e a mensagem nomeia QUAL — um erro de TLS que
/// não diz qual dos três ficheiros falhou manda testar os três.
async fn grpc_over_tls(
    host: &str,
    port: u16,
    tls: &delonix_desktop_core::TlsMaterial,
) -> Result<tonic::transport::Channel, String> {
    use tonic::transport::{Certificate, ClientTlsConfig, Endpoint, Identity};

    let read = |p: &std::path::Path| {
        std::fs::read(p).map_err(|e| format!("TLS: {}: {e}", p.display()))
    };
    let conf = ClientTlsConfig::new()
        .domain_name(host.to_string())
        .ca_certificate(Certificate::from_pem(read(&tls.ca)?))
        .identity(Identity::from_pem(read(&tls.cert)?, read(&tls.key)?));

    Endpoint::from_shared(format!("https://{host}:{port}"))
        .map_err(|e| e.to_string())?
        .tls_config(conf)
        .map_err(|e| format!("TLS com tcp://{host}:{port}: {e}"))?
        .connect()
        .await
        .map_err(|e| format!("não liga ao node-api em tcp://{host}:{port} (gRPC): {e}"))
}

/// Um cliente do ContainerService ligado ao socket local.
async fn container_client(
) -> Result<pb::container_service_client::ContainerServiceClient<tonic::transport::Channel>, String>
{
    Ok(pb::container_service_client::ContainerServiceClient::new(
        grpc_channel().await?,
    ))
}

/// Abre o server-stream de `ContainerService.Logs`. Devolve o `Streaming` de
/// `LogChunk` — quem chama consome e emite por linha.
pub async fn logs_stream(
    name: &str,
    namespace: &str,
    follow: bool,
    tail_lines: i64,
    timestamps: bool,
) -> Result<tonic::Streaming<pb::LogChunk>, String> {
    let mut client = container_client().await?;
    let req = pb::LogsRequest {
        container: name.to_string(),
        namespace: namespace.to_string(),
        follow,
        tail_lines,
        timestamps,
    };
    let resp = client
        .logs(req)
        .await
        .map_err(|e| format!("Logs gRPC: {}", e.message()))?;
    Ok(resp.into_inner())
}

/// `ContainerService.Stats` (unário): uma amostra de métricas do cgroup vivo.
pub async fn stats_once(name: &str, namespace: &str) -> Result<pb::ContainerStats, String> {
    let mut client = container_client().await?;
    let req = pb::StatsRequest {
        name: name.to_string(),
        namespace: namespace.to_string(),
    };
    let resp = client
        .stats(req)
        .await
        .map_err(|e| format!("Stats gRPC: {}", e.message()))?;
    Ok(resp.into_inner())
}

/// `NodeService.WatchEvents` (server-stream): um `Event` por acontecimento do
/// nó. `kinds` vazio = todos; `namespace` filtra. Devolve o `Streaming` — quem
/// chama consome e mapeia cada evento para a UI.
pub async fn events_stream(
    namespace: &str,
    kinds: Vec<String>,
) -> Result<tonic::Streaming<pb::Event>, String> {
    let channel = grpc_channel().await?;
    let mut client = pb::node_service_client::NodeServiceClient::new(channel);
    let req = pb::WatchEventsRequest {
        since: None,
        kinds,
        namespace: namespace.to_string(),
    };
    let resp = client
        .watch_events(req)
        .await
        .map_err(|e| format!("WatchEvents gRPC: {}", e.message()))?;
    Ok(resp.into_inner())
}

/// Uma sessão de `ContainerService.Exec` (bidirecional) aberta: o `tx` envia
/// frames do cliente (stdin, resize) e `responses` traz os frames do servidor
/// (stdout/stderr/exit). O primeiro frame (ExecStart) já foi enviado por
/// [`exec_open`]; quem chama guarda o `tx` para escrever/redimensionar e lê o
/// `responses` até ao fim (exit_code / stream fechado).
pub struct ExecSession {
    pub tx: tokio::sync::mpsc::Sender<pb::ExecRequest>,
    pub responses: tonic::Streaming<pb::ExecResponse>,
}

/// Abre o stream bidirecional de Exec e envia o frame inicial `ExecStart`
/// (command vazio = shell; tty opcional) + um resize inicial quando há TTY.
/// `command` vazio deixa o servidor escolher o shell (bash→sh).
pub async fn exec_open(
    name: &str,
    namespace: &str,
    command: Vec<String>,
    tty: bool,
    rows: u32,
    cols: u32,
) -> Result<ExecSession, String> {
    use tokio_stream::wrappers::ReceiverStream;

    let mut client = container_client().await?;
    let (tx, rx) = tokio::sync::mpsc::channel::<pb::ExecRequest>(64);

    // Frame 1: ExecStart (bufferizado no canal; o tonic lê-o ao ligar).
    let start = pb::ExecRequest {
        frame: Some(pb::exec_request::Frame::Start(pb::ExecStart {
            container: name.to_string(),
            namespace: namespace.to_string(),
            command,
            env: Default::default(),
            workdir: String::new(),
            user: String::new(),
            tty,
        })),
    };
    tx.send(start).await.map_err(|e| e.to_string())?;
    if tty && (rows > 0 || cols > 0) {
        let _ = tx
            .send(pb::ExecRequest {
                frame: Some(pb::exec_request::Frame::Resize(pb::TerminalSize {
                    rows,
                    cols,
                })),
            })
            .await;
    }

    let resp = client
        .exec(ReceiverStream::new(rx))
        .await
        .map_err(|e| format!("Exec gRPC: {}", e.message()))?;
    Ok(ExecSession {
        tx,
        responses: resp.into_inner(),
    })
}
