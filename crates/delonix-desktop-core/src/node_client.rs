//! Cliente HTTP/JSON do contrato `delonix.node.v1`, por **socket Unix** ou por
//! **TCP com TLS mútuo**.
//!
//! Porquê HTTP/1.1 cru e não um stack async + hyper? Para a Fase 1 as leituras
//! do contrato são respostas JSON pequenas e não fragmentadas; um cliente
//! mínimo com `Connection: close` (lê até EOF) prova o contrato sem arrastar
//! tokio/hyper/hyperlocal para o build. Isso não mudou.
//!
//! O que mudou foi o motor, não este ficheiro. Quando isto foi escrito, o
//! endereço era sempre LOCAL e estava certo dizê-lo: a ADR-0010 do runtime
//! rejeitou explicitamente um contrato de nó remoto — *"the API stays local"*
//! — e nomeou o que a reabriria. A **ADR-0096 (Accepted, 2026-11-19)** reabriu-a:
//! o mesmo contrato passa a poder ser servido em `tcp://host:porta` exigindo
//! **TLS mútuo**, com `delonix node enroll` a emitir o `client.crt`/`client.key`
//! e a afixar o `node-ca.crt`. Texto simples em TCP nunca é servido: um listener
//! TCP sem material TLS é recusado, fail-closed, do lado do nó.
//!
//! Por isso há aqui dois transportes e não um. O do socket Unix está **igual ao
//! que estava** — mesmos bytes, mesmas dependências (nenhuma), mesma guarda
//! `SO_PEERCRED` do lado do servidor. O de TCP vive atrás da feature `tls`,
//! desligada por omissão, para que este crate continue a ser o que era para
//! quem só fala com o nó local.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::de::DeserializeOwned;

use crate::error::{CoreError, Result};
use crate::model::{
    ApiRoot, Health, ListProviders, NodeInfo, Operation, SnapshotList, Vm, VmCreate, VmList,
};

/// O namespace de isolamento por defeito do contrato (empty = `default`). A
/// vista de VM do desktop trabalha neste namespace; `*` (todos) é uma extensão
/// futura da UI.
const DEFAULT_NS: &str = "default";

// --- Construtores de caminho REST (puros, testados) -------------------------
//
// Espelham as anotações `google.api.http` de `VirtualMachineService` em
// `proto/delonix/node/v1/compute.proto`. Os nomes de VM/snapshot do engine são
// DNS-like (sem `:`/`/`/espaços — o `transcode` recusaria um `:` no valor de um
// `{var}` simples), por isso não são percent-encoded aqui.

/// `.../virtualmachines` — List (GET) e Create (POST).
fn vm_collection(ns: &str) -> String {
    format!("/v1/namespaces/{ns}/virtualmachines")
}
/// `.../virtualmachines/{name}` — Get (GET) e Delete (DELETE).
fn vm_resource(ns: &str, name: &str) -> String {
    format!("/v1/namespaces/{ns}/virtualmachines/{name}")
}
/// `.../virtualmachines/{name}:{verb}` — Start/Stop/Pause/Resume (POST).
fn vm_verb(ns: &str, name: &str, verb: &str) -> String {
    format!("/v1/namespaces/{ns}/virtualmachines/{name}:{verb}")
}
/// `.../virtualmachines/{vm}/snapshots` — ListSnapshots (GET) e Create (POST).
fn snapshot_collection(ns: &str, vm: &str) -> String {
    format!("/v1/namespaces/{ns}/virtualmachines/{vm}/snapshots")
}
/// `.../snapshots/{snapshot}:restore` — RestoreSnapshot (POST).
fn snapshot_restore(ns: &str, vm: &str, snapshot: &str) -> String {
    format!("/v1/namespaces/{ns}/virtualmachines/{vm}/snapshots/{snapshot}:restore")
}

// Rotas de `ContainerService` (`delonix.node.v1`). As leituras de container
// (List/Get) partilham o mesmo transporte HTTP/JSON das VMs; o streaming de
// Logs (gRPC) é um transporte à parte no crate do desktop. Os nomes de
// container do engine são DNS-like (sem `:`/`/`), por isso não são
// percent-encoded, tal como os de VM.

/// `.../containers` — ListContainers (GET).
fn container_collection(ns: &str) -> String {
    format!("/v1/namespaces/{ns}/containers")
}
/// `.../containers/{name}` — GetContainer (GET) e DeleteContainer (DELETE).
fn container_resource(ns: &str, name: &str) -> String {
    format!("/v1/namespaces/{ns}/containers/{name}")
}
/// `.../containers/{name}:{verb}` — Start/Stop/Kill (POST).
fn container_verb(ns: &str, name: &str, verb: &str) -> String {
    format!("/v1/namespaces/{ns}/containers/{name}:{verb}")
}

// Rotas de `NetworkService` e `VolumeService` (`delonix.node.v1`). Mesmo
// transporte HTTP/JSON das VMs/containers.

/// `.../networks` — ListNetworks (GET) e CreateNetwork (POST).
fn network_collection(ns: &str) -> String {
    format!("/v1/namespaces/{ns}/networks")
}
/// `.../networks/{name}` — GetNetwork (GET) e DeleteNetwork (DELETE).
fn network_resource(ns: &str, name: &str) -> String {
    format!("/v1/namespaces/{ns}/networks/{name}")
}
/// `.../networks/{network}:{verb}` — ConnectContainer/DisconnectContainer (POST).
fn network_verb(ns: &str, network: &str, verb: &str) -> String {
    format!("/v1/namespaces/{ns}/networks/{network}:{verb}")
}
/// `.../volumes` — ListVolumes (GET) e CreateVolume (POST).
fn volume_collection(ns: &str) -> String {
    format!("/v1/namespaces/{ns}/volumes")
}
/// `.../volumes/{name}` — GetVolume (GET) e DeleteVolume (DELETE).
fn volume_resource(ns: &str, name: &str) -> String {
    format!("/v1/namespaces/{ns}/volumes/{name}")
}
/// `.../pods` — ListPods (GET). Os pods são DERIVADOS dos containers no engine.
fn pod_collection(ns: &str) -> String {
    format!("/v1/namespaces/{ns}/pods")
}
/// `.../pods/{name}` — GetPod (GET) e DeletePod (DELETE). O `name` é o id
/// `pod-<nome>` que o ListPods expõe; o engine despe o prefixo.
fn pod_resource(ns: &str, name: &str) -> String {
    format!("/v1/namespaces/{ns}/pods/{name}")
}
/// `/v1/operations/{id}` — GetOperation.
///
/// SEM namespace, e isso é medido e não suposto: a raiz de um nó a sério
/// anuncia `{"rel":"operations","href":"/v1/operations"}`, ao lado de
/// `networks` e `volumes` que são namespaced (ver
/// `reports/2026-10-24-linux-vertical-slice.md`). Uma operação é do NÓ.
fn operation_resource(id: &str) -> String {
    format!("/v1/operations/{id}")
}

/// Onde vive o material TLS deste cliente.
///
/// Caminhos, não bytes: o `client.key` nunca é lido para memória antes de ser
/// preciso, e um `Debug` desta struct mostra caminhos e nunca uma chave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlsMaterial {
    /// A CA que assina o **nó** e que este cliente afixa — o `node-ca.crt` que
    /// o `delonix node enroll` persiste. Não é a CA que valida clientes: essa é
    /// do lado do servidor (`--tls-client-ca`), e trocá-las é o engano fácil.
    pub ca: PathBuf,
    /// O `client.crt` emitido ao operador.
    pub cert: PathBuf,
    /// O `client.key`, que nunca sai desta máquina.
    pub key: PathBuf,
}

/// Como se chega ao nó.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Transport {
    /// O socket Unix local, guardado por `SO_PEERCRED`. O que sempre houve.
    Unix(PathBuf),
    /// TCP com TLS mútuo (ADR-0096 do motor). Exige a feature `tls`; sem ela a
    /// ligação é RECUSADA com essa razão, nunca tentada em texto simples.
    Tcp {
        host: String,
        port: u16,
        tls: TlsMaterial,
    },
}

impl Transport {
    /// Como isto se lê numa mensagem, sem nada de secreto lá dentro.
    pub fn display(&self) -> String {
        match self {
            Transport::Unix(p) => format!("unix://{}", p.display()),
            Transport::Tcp { host, port, .. } => format!("tcp://{host}:{port}"),
        }
    }
}

/// Lê um `DELONIX_NODE_API_ADDR` para um transporte.
///
/// Puro: o ambiente entra por `var`, para que os casos se possam exercer sem
/// mexer no ambiente do processo de teste (que é global e partilhado por
/// todos os testes a correr em paralelo).
pub fn transport_from_addr(addr: &str, var: impl Fn(&str) -> Option<String>) -> Transport {
    if let Some(rest) = addr.strip_prefix("tcp://") {
        let (host, port) = match rest.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse::<u16>().unwrap_or(0)),
            None => (rest.to_string(), 0),
        };
        return Transport::Tcp {
            host,
            port,
            tls: TlsMaterial {
                ca: var("DELONIX_NODE_API_TLS_CA")
                    .unwrap_or_else(|| "node-ca.crt".into())
                    .into(),
                cert: var("DELONIX_NODE_API_TLS_CERT")
                    .unwrap_or_else(|| "client.crt".into())
                    .into(),
                key: var("DELONIX_NODE_API_TLS_KEY")
                    .unwrap_or_else(|| "client.key".into())
                    .into(),
            },
        };
    }
    Transport::Unix(addr.strip_prefix("unix://").unwrap_or(addr).into())
}

/// Um cliente do node-api ligado a um nó concreto.
#[derive(Debug, Clone)]
pub struct NodeClient {
    transport: Transport,
    /// Tempo-limite de leitura e escrita, posto por cada transporte ao ligar.
    ///
    /// Há uma combinação em que nenhum transporte existe — uma plataforma sem
    /// sockets Unix e sem a feature `tls` — e aí este campo não chega a ser
    /// lido. O `allow` é dessa combinação e só dela, para que o campo continue
    /// a contar como morto em qualquer outra. Encontrado pela matriz de CI na
    /// primeira vez que isto foi compilado em Windows.
    #[cfg_attr(all(not(unix), not(feature = "tls")), allow(dead_code))]
    timeout: Duration,
}

impl NodeClient {
    /// Liga ao socket dado (ex.: `$XDG_RUNTIME_DIR/delonix-node.sock` ou
    /// `/run/delonix-node.sock`).
    pub fn new(socket: impl Into<PathBuf>) -> Self {
        Self::with_transport(Transport::Unix(socket.into()))
    }

    /// Liga ao nó dado, qualquer que seja o transporte.
    pub fn with_transport(transport: Transport) -> Self {
        Self {
            transport,
            timeout: Duration::from_secs(15),
        }
    }

    /// O nó por omissão, a partir do ambiente.
    ///
    /// `$DELONIX_NODE_API_ADDR` manda, e aceita duas formas:
    ///   - `unix:///caminho` (ou um caminho nu) — como sempre;
    ///   - `tcp://host:porta` — TLS mútuo, com o material em
    ///     `$DELONIX_NODE_API_TLS_CA` / `_CERT` / `_KEY` (por omissão
    ///     `node-ca.crt`, `client.crt`, `client.key` no directório actual, que
    ///     são os nomes que o `delonix node enroll` escreve).
    ///
    /// Sem a variável: `$XDG_RUNTIME_DIR/delonix-node.sock`, senão
    /// `/run/delonix-node.sock`.
    ///
    /// Uma forma que não se reconheça **não** é tratada como caminho. Antes
    /// disto, um `tcp://h:1` entrava por `unwrap_or(&addr)` e virava um ficheiro
    /// com esse nome; o erro só aparecia como "sem ligação" a um socket
    /// inexistente, que manda o leitor procurar no sítio errado.
    pub fn from_env() -> Self {
        if let Ok(addr) = std::env::var("DELONIX_NODE_API_ADDR") {
            return Self::with_transport(transport_from_addr(&addr, |k| std::env::var(k).ok()));
        }
        if let Ok(run) = std::env::var("XDG_RUNTIME_DIR") {
            return Self::new(format!("{run}/delonix-node.sock"));
        }
        Self::new("/run/delonix-node.sock")
    }

    /// Como se chega a este nó.
    pub fn transport(&self) -> &Transport {
        &self.transport
    }

    /// O socket Unix deste cliente, quando é por socket que ele fala.
    ///
    /// `Option` e não `&Path`: um cliente de TCP não tem socket nenhum, e
    /// devolver um caminho inventado para ele seria uma mentira que o chamador
    /// não tem como detectar.
    pub fn socket(&self) -> Option<&Path> {
        match &self.transport {
            Transport::Unix(p) => Some(p),
            Transport::Tcp { .. } => None,
        }
    }

    /// GET de um caminho, devolvendo o corpo JSON cru.
    pub fn get_raw(&self, path: &str) -> Result<serde_json::Value> {
        let body = self.request("GET", path)?;
        serde_json::from_slice(&body).map_err(CoreError::Json)
    }

    /// GET tipado.
    pub fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let body = self.request("GET", path)?;
        serde_json::from_slice(&body).map_err(CoreError::Json)
    }

    pub fn api_root(&self) -> Result<ApiRoot> {
        self.get("/v1")
    }
    pub fn node_info(&self) -> Result<NodeInfo> {
        self.get("/v1/node")
    }
    pub fn health(&self) -> Result<Health> {
        self.get("/v1/node/health")
    }
    pub fn providers(&self) -> Result<ListProviders> {
        self.get("/v1/providers")
    }

    /// POST tipado de um corpo JSON, desserializando a resposta. Uma resposta
    /// 2xx de corpo vazio (algum endpoint pode não devolver `Operation`) é lida
    /// como `{}` — os campos opcionais dos DTOs degradam para o default.
    pub fn post<T: DeserializeOwned>(&self, path: &str, body: &[u8]) -> Result<T> {
        self.recv_typed("POST", path, Some(body))
    }

    /// DELETE tipado (sem corpo de pedido). Mesma tolerância a corpo de resposta
    /// vazio que [`Self::post`].
    pub fn delete<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.recv_typed("DELETE", path, None)
    }

    fn recv_typed<T: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
    ) -> Result<T> {
        let raw = self.send(method, path, body)?;
        let bytes: &[u8] = if raw.iter().all(u8::is_ascii_whitespace) {
            b"{}"
        } else {
            &raw
        };
        serde_json::from_slice(bytes).map_err(CoreError::Json)
    }

    // --- VirtualMachineService (`delonix.node.v1` §5) -----------------------

    /// `ListVirtualMachines` — `GET /v1/namespaces/{ns}/virtualmachines`.
    pub fn vms(&self) -> Result<VmList> {
        self.get(&vm_collection(DEFAULT_NS))
    }
    /// `GetVirtualMachine` — `GET /v1/namespaces/{ns}/virtualmachines/{name}`.
    pub fn vm(&self, name: &str) -> Result<Vm> {
        self.get(&vm_resource(DEFAULT_NS, name))
    }
    /// `CreateVirtualMachine` — `POST /v1/namespaces/{ns}/virtualmachines` (body `*`).
    pub fn vm_create(&self, req: &VmCreate) -> Result<Operation> {
        let body = serde_json::to_vec(req).map_err(CoreError::Json)?;
        self.post(&vm_collection(DEFAULT_NS), &body)
    }
    /// `StartVirtualMachine` — `POST .../{name}:start` (body `*`).
    pub fn vm_start(&self, name: &str) -> Result<Operation> {
        self.post(&vm_verb(DEFAULT_NS, name, "start"), b"{}")
    }
    /// `StopVirtualMachine` — `POST .../{name}:stop` (body `*`). Mantém o disco
    /// (destruir é [`Self::vm_delete`]).
    pub fn vm_stop(&self, name: &str) -> Result<Operation> {
        self.post(&vm_verb(DEFAULT_NS, name, "stop"), b"{}")
    }
    /// `DeleteVirtualMachine` — `DELETE .../{name}`.
    pub fn vm_delete(&self, name: &str) -> Result<Operation> {
        self.delete(&vm_resource(DEFAULT_NS, name))
    }
    /// `CreateSnapshot` — `POST .../{vm}/snapshots` (body `*`, `{snapshot}` no corpo).
    pub fn vm_snapshot_create(&self, name: &str, snapshot: &str) -> Result<Operation> {
        let body = serde_json::json!({ "snapshot": snapshot });
        let body = serde_json::to_vec(&body).map_err(CoreError::Json)?;
        self.post(&snapshot_collection(DEFAULT_NS, name), &body)
    }
    /// `ListSnapshots` — `GET .../{vm}/snapshots`.
    pub fn vm_snapshots(&self, name: &str) -> Result<SnapshotList> {
        self.get(&snapshot_collection(DEFAULT_NS, name))
    }
    /// `RestoreSnapshot` — `POST .../{vm}/snapshots/{snapshot}:restore` (body `*`).
    pub fn vm_snapshot_restore(&self, name: &str, snapshot: &str) -> Result<Operation> {
        self.post(&snapshot_restore(DEFAULT_NS, name, snapshot), b"{}")
    }

    // --- OperationService (`delonix.node.v1`) -------------------------------
    //
    // Uma mutação não devolve o recurso mudado — devolve uma `Operation`, e o
    // trabalho acontece DEPOIS. Sem uma leitura da operação, quem chama fica
    // sem saber se acabou, e um `Operation` com
    // `state: "OPERATION_STATE_RUNNING"` lido como
    // "feito" é a forma mais silenciosa de errar isto.
    //
    // Só `GetOperation`: o `ListOperations` precisaria do nome do envelope da
    // lista, e esse não está em nenhuma captura que eu tenha. Adivinhá-lo daria
    // um campo que desserializa para vazio sem erro nenhum — todos os campos do
    // modelo têm `#[serde(default)]` —, que é precisamente o erro invisível que
    // o cabeçalho do nó falso descreve.

    /// `GetOperation` — `GET /v1/operations/{id}`.
    pub fn operation(&self, id: &str) -> Result<Operation> {
        self.get(&operation_resource(id))
    }

    // --- ContainerService (`delonix.node.v1`) -------------------------------
    //
    // Leituras (List/Get) pelo mesmo transporte HTTP/JSON das VMs. Devolvem o
    // JSON CRU do contrato (meta/spec/status): a UI serializa-o na aba
    // "Inspecionar" sem um DTO tipado — o contrato de container é mais largo que
    // a `WorkloadRow` e a aba mostra-o tal como vem. Um 501 DX-6001
    // (ContainerService não servido) sobe como `CoreError::Http { status: 501 }`.

    /// `ListContainers` — `GET /v1/namespaces/{ns}/containers`.
    pub fn containers(&self, ns: &str) -> Result<serde_json::Value> {
        self.get_raw(&container_collection(ns))
    }
    /// `GetContainer` — `GET /v1/namespaces/{ns}/containers/{name}`.
    pub fn container(&self, ns: &str, name: &str) -> Result<serde_json::Value> {
        self.get_raw(&container_resource(ns, name))
    }
    /// `CreateContainer` — `POST /v1/namespaces/{ns}/containers`. O `body` é o
    /// CreateContainerRequest (`{name, spec:{…}}`); o namespace vem do caminho.
    /// Devolve uma Operation (o record nasce `Created`; o Start é à parte).
    pub fn container_create(
        &self,
        ns: &str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let body = serde_json::to_vec(body).map_err(CoreError::Json)?;
        self.post(&container_collection(ns), &body)
    }
    /// `StartContainer` — `POST .../{name}:start` (body `*`). Devolve o Container.
    pub fn container_start(&self, ns: &str, name: &str) -> Result<serde_json::Value> {
        self.post(&container_verb(ns, name, "start"), b"{}")
    }
    /// `StopContainer` — `POST .../{name}:stop` (body `*`). Paragem graciosa.
    pub fn container_stop(&self, ns: &str, name: &str) -> Result<serde_json::Value> {
        self.post(&container_verb(ns, name, "stop"), b"{}")
    }
    /// `KillContainer` — `POST .../{name}:kill` (body `*`). SIGKILL imediato.
    pub fn container_kill(&self, ns: &str, name: &str) -> Result<serde_json::Value> {
        self.post(&container_verb(ns, name, "kill"), b"{}")
    }
    /// `DeleteContainer` — `DELETE .../{name}`. Devolve uma Operation.
    pub fn container_delete(&self, ns: &str, name: &str) -> Result<serde_json::Value> {
        self.delete(&container_resource(ns, name))
    }
    /// Reiniciar: o ContainerService não tem RPC `Restart`; compõe-se de
    /// `StopContainer` seguido de `StartContainer` (como o `delonix restart`).
    pub fn container_restart(&self, ns: &str, name: &str) -> Result<serde_json::Value> {
        self.container_stop(ns, name)?;
        self.container_start(ns, name)
    }

    // --- NetworkService (`delonix.node.v1`) ---------------------------------
    //
    // Leituras cruas (meta/spec/conditions). A UI normaliza; os MEMBROS de uma
    // rede (containers ligados, com IP) NÃO vêm aqui — reconstroem-se cruzando
    // com os containers (`spec.networks[].ipv4_address`), no frontend.

    /// `ListNetworks` — `GET /v1/namespaces/{ns}/networks`.
    pub fn networks(&self, ns: &str) -> Result<serde_json::Value> {
        self.get_raw(&network_collection(ns))
    }
    /// `GetNetwork` — `GET /v1/namespaces/{ns}/networks/{name}`.
    pub fn network(&self, ns: &str, name: &str) -> Result<serde_json::Value> {
        self.get_raw(&network_resource(ns, name))
    }
    /// `CreateNetwork` — `POST .../networks` (body `{name, spec}`). `topology` é o
    /// nome do enum proto3 JSON (ex. `NETWORK_TOPOLOGY_BRIDGE`); `ipv4_cidr` vazio
    /// = alocado pelo provider.
    pub fn network_create(
        &self,
        ns: &str,
        name: &str,
        topology: &str,
        ipv4_cidr: &str,
    ) -> Result<serde_json::Value> {
        let mut spec = serde_json::json!({ "topology": topology });
        if !ipv4_cidr.is_empty() {
            spec["ipv4_cidr"] = serde_json::json!(ipv4_cidr);
        }
        let body = serde_json::json!({ "name": name, "spec": spec });
        let body = serde_json::to_vec(&body).map_err(CoreError::Json)?;
        self.post(&network_collection(ns), &body)
    }
    /// `DeleteNetwork` — `DELETE .../networks/{name}`.
    pub fn network_delete(&self, ns: &str, name: &str) -> Result<serde_json::Value> {
        self.delete(&network_resource(ns, name))
    }
    /// `ConnectContainer` — `POST .../networks/{network}:connect` (body `*`).
    pub fn network_connect(
        &self,
        ns: &str,
        network: &str,
        container: &str,
    ) -> Result<serde_json::Value> {
        let body =
            serde_json::json!({ "network": network, "container": container, "namespace": ns });
        let body = serde_json::to_vec(&body).map_err(CoreError::Json)?;
        self.post(&network_verb(ns, network, "connect"), &body)
    }
    /// `DisconnectContainer` — `POST .../networks/{network}:disconnect` (body `*`).
    pub fn network_disconnect(
        &self,
        ns: &str,
        network: &str,
        container: &str,
    ) -> Result<serde_json::Value> {
        let body =
            serde_json::json!({ "network": network, "container": container, "namespace": ns });
        let body = serde_json::to_vec(&body).map_err(CoreError::Json)?;
        self.post(&network_verb(ns, network, "disconnect"), &body)
    }

    // --- VolumeService (`delonix.node.v1`) ----------------------------------
    //
    // A LISTA não mede o tamanho (rootless: os diretórios pertencem a outro uid;
    // ver condition UsageMeasured) nem lista quem monta cada volume — o `usedBy`
    // reconstrói-se cruzando com os containers (`spec.mounts[].volume`).

    /// `ListVolumes` — `GET /v1/namespaces/{ns}/volumes`.
    pub fn volumes(&self, ns: &str) -> Result<serde_json::Value> {
        self.get_raw(&volume_collection(ns))
    }
    /// `GetVolume` — `GET /v1/namespaces/{ns}/volumes/{name}`.
    pub fn volume(&self, ns: &str, name: &str) -> Result<serde_json::Value> {
        self.get_raw(&volume_resource(ns, name))
    }
    /// `CreateVolume` — `POST .../volumes` (body `{name}`; o source local é o default).
    pub fn volume_create(&self, ns: &str, name: &str) -> Result<serde_json::Value> {
        let body = serde_json::json!({ "name": name });
        let body = serde_json::to_vec(&body).map_err(CoreError::Json)?;
        self.post(&volume_collection(ns), &body)
    }
    /// `DeleteVolume` — `DELETE .../volumes/{name}`.
    pub fn volume_delete(&self, ns: &str, name: &str) -> Result<serde_json::Value> {
        self.delete(&volume_resource(ns, name))
    }

    // --- PodService (`delonix.node.v1`) -------------------------------------
    //
    // Os pods são DERIVADOS dos containers no engine (sem store próprio). Só a
    // leitura é servida; create/delete ficam 501 → a GUI só os LISTA.

    /// `ListPods` — `GET /v1/namespaces/{ns}/pods` (devolve `{pods: [...]}`).
    pub fn pods(&self, ns: &str) -> Result<serde_json::Value> {
        self.get_raw(&pod_collection(ns))
    }
    /// `CreatePod` — `POST /v1/namespaces/{ns}/pods`. O `body` é o
    /// CreatePodRequest em JSON (`{name, spec:{containers:[…]}, …}`); o namespace
    /// vem do caminho. Devolve a Operation já terminal.
    pub fn pod_create(&self, ns: &str, body: &serde_json::Value) -> Result<serde_json::Value> {
        let body = serde_json::to_vec(body).map_err(CoreError::Json)?;
        self.post(&pod_collection(ns), &body)
    }
    /// `DeletePod` — `DELETE /v1/namespaces/{ns}/pods/{name}[?force=true]`.
    /// O `name` é o id `pod-<nome>` do ListPods; `force` para um pod a correr.
    /// Devolve a Operation já terminal (o engine corre a remoção síncrona).
    pub fn pod_delete(&self, ns: &str, name: &str, force: bool) -> Result<serde_json::Value> {
        let path = pod_resource(ns, name);
        let path = if force {
            format!("{path}?force=true")
        } else {
            path
        };
        self.delete(&path)
    }

    // --- ImageService (`delonix.node.v1`) -----------------------------------
    //
    // Imagens são NODE-WIDE (não-namespaced): `/v1/images`, `/v1/images:get`,
    // `/v1/images:pull`, `/v1/images:delete`. A lista não traz `created` nem
    // `orphan` (o contrato não os tem) — a UI deriva o uso dos containers.

    /// `ListImages` — `GET /v1/images`.
    pub fn images(&self) -> Result<serde_json::Value> {
        self.get_raw("/v1/images")
    }
    /// `PullImage` — `POST /v1/images:pull` (body `{reference, platform}`).
    /// Síncrona: devolve a Operation já terminal (o pull corre até ao fim).
    pub fn image_pull(&self, reference: &str, platform: &str) -> Result<serde_json::Value> {
        let body = serde_json::json!({ "reference": reference, "platform": platform });
        let body = serde_json::to_vec(&body).map_err(CoreError::Json)?;
        self.post("/v1/images:pull", &body)
    }
    /// `DeleteImage` — `POST /v1/images:delete` (body `{reference}`).
    pub fn image_delete(&self, reference: &str) -> Result<serde_json::Value> {
        let body = serde_json::json!({ "reference": reference });
        let body = serde_json::to_vec(&body).map_err(CoreError::Json)?;
        self.post("/v1/images:delete", &body)
    }

    // --- StackService (`delonix.node.v1`) -----------------------------------
    //
    // O manifesto é `bytes` (proto3 JSON = base64). As rotas são custom-verb em
    // `/v1/stacks/{stack}:plan|apply|destroy`. Plan devolve um StackPlan; apply e
    // destroy uma Operation (já terminal — o engine corre a bem/mal síncrono).

    /// `PlanStack` — o que um apply MUDARIA, sem mudar nada.
    pub fn stack_plan(
        &self,
        stack: &str,
        manifest: &[u8],
        prune: bool,
    ) -> Result<serde_json::Value> {
        let body = serde_json::json!({ "manifest": base64_encode(manifest), "prune": prune });
        let body = serde_json::to_vec(&body).map_err(CoreError::Json)?;
        self.post(&format!("/v1/stacks/{stack}:plan"), &body)
    }
    /// `ApplyStack` — materializa o manifesto.
    pub fn stack_apply(
        &self,
        stack: &str,
        manifest: &[u8],
        prune: bool,
        replace: &[String],
    ) -> Result<serde_json::Value> {
        let body = serde_json::json!({
            "manifest": base64_encode(manifest),
            "prune": prune,
            "replace": replace,
        });
        let body = serde_json::to_vec(&body).map_err(CoreError::Json)?;
        self.post(&format!("/v1/stacks/{stack}:apply"), &body)
    }
    /// `DestroyStack` — remove tudo o que o stack possui.
    pub fn stack_destroy(&self, stack: &str, manifest: &[u8]) -> Result<serde_json::Value> {
        let body = serde_json::json!({ "manifest": base64_encode(manifest) });
        let body = serde_json::to_vec(&body).map_err(CoreError::Json)?;
        self.post(&format!("/v1/stacks/{stack}:destroy"), &body)
    }

    /// Abre o canal até ao nó, pelo transporte configurado.
    ///
    /// Devolve algo que se lê e escreve, e mais nada: daqui para baixo o HTTP
    /// é idêntico nos dois casos, que é o que permite que o socket Unix não
    /// mude um único byte.
    fn connect(&self) -> Result<Box<dyn ReadWrite>> {
        match &self.transport {
            Transport::Unix(path) => self.connect_unix(path),
            Transport::Tcp { host, port, tls } => self.connect_tcp(host, *port, tls),
        }
    }

    #[cfg(unix)]
    fn connect_unix(&self, path: &Path) -> Result<Box<dyn ReadWrite>> {
        use std::os::unix::net::UnixStream;
        let stream = UnixStream::connect(path).map_err(|e| CoreError::Connect {
            socket: format!("unix://{}", path.display()),
            source: e,
        })?;
        stream.set_read_timeout(Some(self.timeout)).ok();
        stream.set_write_timeout(Some(self.timeout)).ok();
        Ok(Box::new(stream))
    }

    /// O Windows não tem sockets Unix. "Ainda não há caminho por aqui", não
    /// "é impossível": o caminho que existe para esta máquina é o `tcp://` com
    /// TLS mútuo, e a mensagem di-lo em vez de deixar o leitor à procura.
    #[cfg(not(unix))]
    fn connect_unix(&self, path: &Path) -> Result<Box<dyn ReadWrite>> {
        Err(CoreError::Connect {
            socket: format!("unix://{}", path.display()),
            source: std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "esta plataforma não tem sockets Unix — use DELONIX_NODE_API_ADDR=tcp://host:porta com TLS mútuo",
            ),
        })
    }

    #[cfg(feature = "tls")]
    fn connect_tcp(&self, host: &str, port: u16, tls: &TlsMaterial) -> Result<Box<dyn ReadWrite>> {
        let endpoint = format!("tcp://{host}:{port}");
        let config = tls_config(tls, &endpoint)?;
        let server = rustls_pki_types::ServerName::try_from(host.to_string()).map_err(|_| {
            CoreError::Tls {
                endpoint: endpoint.clone(),
                detail: format!("{host} não é um nome válido para verificar o certificado do nó"),
            }
        })?;
        let conn = rustls::ClientConnection::new(config, server).map_err(|e| CoreError::Tls {
            endpoint: endpoint.clone(),
            detail: e.to_string(),
        })?;
        let sock = std::net::TcpStream::connect((host, port)).map_err(|e| CoreError::Connect {
            socket: endpoint.clone(),
            source: e,
        })?;
        sock.set_read_timeout(Some(self.timeout)).ok();
        sock.set_write_timeout(Some(self.timeout)).ok();
        Ok(Box::new(rustls::StreamOwned::new(conn, sock)))
    }

    /// Sem a feature `tls`, um endereço TCP é RECUSADO e não tentado.
    ///
    /// Texto simples em TCP seria a conversa com o nó — a superfície de maior
    /// privilégio que há — a passar na rede sem autenticação nenhuma. O nó
    /// recusa-o do lado dele (ADR-0096, fail-closed); este cliente recusa-o do
    /// lado de cá, para que a razão apareça aqui e não como um encerramento
    /// seco da ligação.
    #[cfg(not(feature = "tls"))]
    fn connect_tcp(&self, host: &str, port: u16, _tls: &TlsMaterial) -> Result<Box<dyn ReadWrite>> {
        Err(CoreError::Tls {
            endpoint: format!("tcp://{host}:{port}"),
            detail: "este build não traz a feature `tls`; um nó remoto exige TLS mútuo e texto simples nunca é tentado".into(),
        })
    }

    /// GET/DELETE sem corpo de pedido (compat com os leitores existentes).
    fn request(&self, method: &str, path: &str) -> Result<Vec<u8>> {
        self.send(method, path, None)
    }

    /// Classifica um erro do canal.
    ///
    /// Um `io::Error` que traz um erro do **rustls** por dentro não é um erro
    /// de I/O qualquer: é o TLS a recusar, e o handshake acontece na primeira
    /// escrita, por isso é aqui que ele aparece. Medido, antes disto existir:
    /// uma CA errada dava `io: invalid peer certificate: UnknownIssuer` — a
    /// razão estava lá e o SUJEITO não, porque a variante `Io` não carrega o
    /// endereço. Numa UI com mais de um nó configurado, isso é um erro que não
    /// diz contra quem.
    fn erro_de_canal(&self, e: std::io::Error) -> CoreError {
        #[cfg(feature = "tls")]
        if let Some(interno) = e.get_ref() {
            if let Some(tls) = interno.downcast_ref::<rustls::Error>() {
                return CoreError::Tls {
                    endpoint: self.transport.display(),
                    detail: tls.to_string(),
                };
            }
        }
        CoreError::Io(e)
    }

    /// HTTP/1.1 mínimo sobre o socket, `Connection: close`. Com `body`, anexa
    /// `Content-Type: application/json` + `Content-Length` e escreve o corpo.
    /// Devolve o corpo da resposta (bytes). Erros do servidor viram
    /// `CoreError::Http` com o problema RFC 9457 anexado quando presente.
    fn send(&self, method: &str, path: &str, body: Option<&[u8]>) -> Result<Vec<u8>> {
        let mut stream = self.connect()?;

        let mut req = format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\nAccept: application/json\r\nConnection: close\r\n"
        );
        if let Some(b) = body {
            req.push_str(&format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                b.len()
            ));
        }
        req.push_str("\r\n");
        stream
            .write_all(req.as_bytes())
            .map_err(|e| self.erro_de_canal(e))?;
        if let Some(b) = body {
            stream.write_all(b).map_err(|e| self.erro_de_canal(e))?;
        }

        let mut raw = Vec::new();
        stream
            .read_to_end(&mut raw)
            .map_err(|e| self.erro_de_canal(e))?;

        let (status, body) = split_http(&raw)?;
        if !(200..300).contains(&status) {
            let detail = String::from_utf8_lossy(body).to_string();
            return Err(CoreError::Http { status, detail });
        }
        Ok(body.to_vec())
    }
}

/// Separa a resposta HTTP/1.1 em (status, corpo). Suporta `Connection: close`
/// (corpo até EOF) e `Content-Length`; não lida com `Transfer-Encoding: chunked`
/// — o que basta às leituras não-stream do contrato. O streaming terá o seu
/// próprio transporte.
fn split_http(raw: &[u8]) -> Result<(u16, &[u8])> {
    let sep = find(raw, b"\r\n\r\n")
        .ok_or_else(|| CoreError::Protocol("resposta HTTP sem fim de cabeçalhos".into()))?;
    let head = &raw[..sep];
    let body = &raw[sep + 4..];

    let head_str = String::from_utf8_lossy(head);
    let status_line = head_str
        .lines()
        .next()
        .ok_or_else(|| CoreError::Protocol("resposta HTTP vazia".into()))?;
    // "HTTP/1.1 200 OK"
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| CoreError::Protocol(format!("status line inválida: {status_line}")))?;

    Ok((status, body))
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Base64 standard (RFC 4648, com padding) — para os campos `bytes` do proto3
/// JSON (o manifesto do StackService). Inline para não arrastar a crate `base64`
/// só por um campo.
fn base64_encode(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            T[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Um canal: lê-se e escreve-se, e é só isso que o HTTP daqui precisa.
pub trait ReadWrite: Read + Write {}
impl<T: Read + Write> ReadWrite for T {}

/// Constrói a configuração de cliente: afixa a CA do nó e apresenta o nosso par.
///
/// Fail-closed em cada passo. Um ficheiro em falta, vazio ou que não contenha
/// um único certificado é um erro com o caminho lá dentro — nunca um
/// `ClientConfig` sem âncoras, que aceitaria qualquer nó que atendesse.
#[cfg(feature = "tls")]
fn tls_config(tls: &TlsMaterial, endpoint: &str) -> Result<std::sync::Arc<rustls::ClientConfig>> {
    use std::fs::File;
    use std::io::BufReader;

    let err = |detail: String| CoreError::Tls {
        endpoint: endpoint.to_string(),
        detail,
    };
    let open = |p: &Path| -> Result<BufReader<File>> {
        File::open(p)
            .map(BufReader::new)
            .map_err(|e| err(format!("{}: {e}", p.display())))
    };

    let mut roots = rustls::RootCertStore::empty();
    let mut added = 0usize;
    for cert in rustls_pemfile::certs(&mut open(&tls.ca)?) {
        let cert = cert.map_err(|e| err(format!("{}: {e}", tls.ca.display())))?;
        roots
            .add(cert)
            .map_err(|e| err(format!("{}: {e}", tls.ca.display())))?;
        added += 1;
    }
    if added == 0 {
        return Err(err(format!(
            "{} não tem nenhum certificado — sem CA afixada, qualquer nó que atendesse seria aceite",
            tls.ca.display()
        )));
    }

    let chain: std::result::Result<Vec<_>, _> =
        rustls_pemfile::certs(&mut open(&tls.cert)?).collect();
    let chain = chain.map_err(|e| err(format!("{}: {e}", tls.cert.display())))?;
    if chain.is_empty() {
        return Err(err(format!(
            "{} não tem nenhum certificado de cliente",
            tls.cert.display()
        )));
    }
    let key = rustls_pemfile::private_key(&mut open(&tls.key)?)
        .map_err(|e| err(format!("{}: {e}", tls.key.display())))?
        .ok_or_else(|| {
            err(format!(
                "{} não tem nenhuma chave privada",
                tls.key.display()
            ))
        })?;

    rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_client_auth_cert(chain, key)
        .map(std::sync::Arc::new)
        .map_err(|e| err(e.to_string()))
}

#[cfg(test)]
mod base64_tests {
    use super::base64_encode;
    #[test]
    fn base64_matches_rfc_examples() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }
}

#[cfg(test)]
mod transport_tests {
    use super::*;

    /// O ambiente entra por aqui, para os casos não dependerem do ambiente
    /// real do processo de teste (que é global e partilhado pelos testes a
    /// correr em paralelo).
    fn no_vars(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn um_caminho_nu_ou_com_unix_continua_a_ser_o_socket_de_sempre() {
        assert_eq!(
            transport_from_addr("/run/delonix-node.sock", no_vars),
            Transport::Unix("/run/delonix-node.sock".into())
        );
        assert_eq!(
            transport_from_addr("unix:///run/delonix-node.sock", no_vars),
            Transport::Unix("/run/delonix-node.sock".into())
        );
    }

    #[test]
    fn um_endereco_tcp_nao_e_lido_como_caminho() {
        // O defeito que isto fecha: `strip_prefix("unix://").unwrap_or(addr)`
        // devolvia o endereço inteiro, e "tcp://no:9443" virava um FICHEIRO com
        // esse nome. O erro saía como "sem ligação" a um socket inexistente,
        // que manda procurar no sítio errado.
        let t = transport_from_addr("tcp://no.exemplo:9443", no_vars);
        assert_eq!(
            t,
            Transport::Tcp {
                host: "no.exemplo".into(),
                port: 9443,
                tls: TlsMaterial {
                    ca: "node-ca.crt".into(),
                    cert: "client.crt".into(),
                    key: "client.key".into(),
                },
            }
        );
    }

    #[test]
    fn o_material_tls_vem_do_ambiente_quando_dado() {
        let t = transport_from_addr("tcp://no:9443", |k| match k {
            "DELONIX_NODE_API_TLS_CA" => Some("/etc/dlx/node-ca.crt".into()),
            "DELONIX_NODE_API_TLS_CERT" => Some("/etc/dlx/client.crt".into()),
            "DELONIX_NODE_API_TLS_KEY" => Some("/etc/dlx/client.key".into()),
            _ => None,
        });
        match t {
            Transport::Tcp { tls, .. } => {
                assert_eq!(tls.ca, PathBuf::from("/etc/dlx/node-ca.crt"));
                assert_eq!(tls.cert, PathBuf::from("/etc/dlx/client.crt"));
                assert_eq!(tls.key, PathBuf::from("/etc/dlx/client.key"));
            }
            other => panic!("esperava TCP, veio {other:?}"),
        }
    }

    #[test]
    fn um_ipv6_com_porta_parte_na_ultima_dois_pontos() {
        match transport_from_addr("tcp://[::1]:9443", no_vars) {
            Transport::Tcp { host, port, .. } => {
                assert_eq!(host, "[::1]");
                assert_eq!(port, 9443);
            }
            other => panic!("esperava TCP, veio {other:?}"),
        }
    }

    #[test]
    fn o_socket_de_um_cliente_tcp_e_none_e_nao_um_caminho_inventado() {
        let c = NodeClient::with_transport(transport_from_addr("tcp://no:9443", no_vars));
        assert!(c.socket().is_none());
        assert_eq!(c.transport().display(), "tcp://no:9443");

        let u = NodeClient::new("/run/delonix-node.sock");
        assert_eq!(u.socket(), Some(Path::new("/run/delonix-node.sock")));
        assert_eq!(u.transport().display(), "unix:///run/delonix-node.sock");
    }

    /// Sem a feature, um nó remoto é RECUSADO — nunca tentado em texto simples.
    #[test]
    #[cfg(not(feature = "tls"))]
    fn sem_a_feature_tls_um_no_remoto_e_recusado_com_a_razao() {
        let c = NodeClient::with_transport(transport_from_addr("tcp://no:9443", no_vars));
        let e = c.get_raw("/v1").expect_err("tinha de recusar");
        match e {
            CoreError::Tls { endpoint, detail } => {
                assert_eq!(endpoint, "tcp://no:9443");
                assert!(
                    detail.contains("tls"),
                    "a razão tem de nomear a feature: {detail}"
                );
            }
            other => panic!("esperava Tls, veio {other}"),
        }
    }

    /// Com a feature, um material que não existe falha a dizer QUAL ficheiro,
    /// antes de qualquer pacote sair para a rede.
    #[test]
    #[cfg(feature = "tls")]
    fn material_tls_em_falta_falha_fechado_e_nomeia_o_ficheiro() {
        let c = NodeClient::with_transport(Transport::Tcp {
            host: "no".into(),
            port: 9443,
            tls: TlsMaterial {
                ca: "/nao/existe/node-ca.crt".into(),
                cert: "/nao/existe/client.crt".into(),
                key: "/nao/existe/client.key".into(),
            },
        });
        let e = c.get_raw("/v1").expect_err("tinha de recusar");
        match e {
            CoreError::Tls { detail, .. } => {
                assert!(
                    detail.contains("node-ca.crt"),
                    "tem de nomear o ficheiro: {detail}"
                )
            }
            other => panic!("esperava Tls, veio {other}"),
        }
    }

    /// Uma CA vazia não dá um cliente sem âncoras — dá um erro.
    #[test]
    #[cfg(feature = "tls")]
    fn uma_ca_sem_certificados_e_recusada_em_vez_de_aceitar_qualquer_no() {
        let dir = std::env::temp_dir().join(format!("dlx-tls-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ca = dir.join("node-ca.crt");
        std::fs::write(&ca, b"# nada aqui\n").unwrap();
        let c = NodeClient::with_transport(Transport::Tcp {
            host: "no".into(),
            port: 9443,
            tls: TlsMaterial {
                ca: ca.clone(),
                cert: ca.clone(),
                key: ca.clone(),
            },
        });
        // A limpeza vem ANTES de qualquer asserção: um `expect` que rebente
        // depois dela deixaria a pasta em /tmp para sempre.
        let r = c.get_raw("/v1");
        std::fs::remove_dir_all(&dir).ok();
        match r.expect_err("tinha de recusar") {
            // A frase tem de ser a DESTA falha. A primeira versão deste teste
            // procurava "não tem nenhum certificado", que também casa com o
            // erro seguinte ("...de cliente") — e por isso passava com a
            // protecção removida. Um teste que passa sem o que guarda não é um
            // teste.
            CoreError::Tls { detail, .. } => assert!(
                detail.contains("sem CA afixada"),
                "a razão tem de ser a CA vazia: {detail}"
            ),
            other => panic!("esperava Tls, veio {other}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{VmNetworkAttachment, VmSpec};

    #[test]
    fn vm_routes_match_the_contract_templates() {
        // Fonte: `google.api.http` de VirtualMachineService em
        // proto/delonix/node/v1/compute.proto.
        assert_eq!(
            vm_collection("default"),
            "/v1/namespaces/default/virtualmachines"
        );
        assert_eq!(
            vm_resource("default", "web"),
            "/v1/namespaces/default/virtualmachines/web"
        );
        assert_eq!(
            vm_verb("default", "web", "start"),
            "/v1/namespaces/default/virtualmachines/web:start"
        );
        assert_eq!(
            vm_verb("default", "web", "stop"),
            "/v1/namespaces/default/virtualmachines/web:stop"
        );
        // Uma operação é do NÓ e não de um namespace: nada de
        // `/v1/namespaces/default/operations/...`.
        assert_eq!(operation_resource("op-0001"), "/v1/operations/op-0001");
        assert_eq!(
            snapshot_collection("default", "web"),
            "/v1/namespaces/default/virtualmachines/web/snapshots"
        );
        assert_eq!(
            snapshot_restore("default", "web", "nightly"),
            "/v1/namespaces/default/virtualmachines/web/snapshots/nightly:restore"
        );
    }

    #[test]
    fn container_routes_match_the_contract_templates() {
        // Fonte: `google.api.http` de ContainerService em
        // proto/delonix/node/v1/compute.proto (List/Get).
        assert_eq!(
            container_collection("default"),
            "/v1/namespaces/default/containers"
        );
        assert_eq!(
            container_resource("default", "odoo-16"),
            "/v1/namespaces/default/containers/odoo-16"
        );
        assert_eq!(
            container_verb("default", "odoo-16", "start"),
            "/v1/namespaces/default/containers/odoo-16:start"
        );
        assert_eq!(
            container_verb("default", "odoo-16", "stop"),
            "/v1/namespaces/default/containers/odoo-16:stop"
        );
        assert_eq!(
            container_verb("default", "odoo-16", "kill"),
            "/v1/namespaces/default/containers/odoo-16:kill"
        );
    }

    #[test]
    fn network_and_volume_routes_match_the_contract_templates() {
        // Fonte: `google.api.http` de NetworkService/VolumeService em infra.proto.
        assert_eq!(
            network_collection("default"),
            "/v1/namespaces/default/networks"
        );
        assert_eq!(
            network_resource("default", "edge"),
            "/v1/namespaces/default/networks/edge"
        );
        assert_eq!(
            network_verb("default", "edge", "connect"),
            "/v1/namespaces/default/networks/edge:connect"
        );
        assert_eq!(
            volume_collection("default"),
            "/v1/namespaces/default/volumes"
        );
        assert_eq!(
            volume_resource("default", "pgdata"),
            "/v1/namespaces/default/volumes/pgdata"
        );
    }

    #[test]
    fn parses_a_list_response_with_proto3_json_int64_as_string() {
        // Forma REAL: `preserve_proto_field_names()` (snake_case) e `int64`
        // (memory_bytes/disk_bytes) como STRING.
        let raw = r#"{
          "virtual_machines": [
            {
              "meta": {"name": "web", "namespace": "default"},
              "spec": {
                "image": "ubuntu.qcow2", "vcpus": 2,
                "memory_bytes": "2147483648", "disk_bytes": "0",
                "networks": [{"network": "ingress", "ipv4_address": "10.0.0.2"}],
                "provider": "cloud-hypervisor"
              },
              "status": {
                "phase": "VIRTUAL_MACHINE_PHASE_RUNNING", "provider": "cloud-hypervisor",
                "ip_addresses": ["10.0.0.2"], "ip_predicted": false
              }
            }
          ],
          "page": {"next_page_token": ""}
        }"#;
        let list: VmList = serde_json::from_str(raw).unwrap();
        assert_eq!(list.virtual_machines.len(), 1);
        let vm = &list.virtual_machines[0];
        assert_eq!(vm.meta.name, "web");
        assert_eq!(vm.spec.vcpus, 2);
        assert_eq!(vm.spec.memory_bytes, 2_147_483_648);
        assert_eq!(vm.spec.networks[0].network, "ingress");
        assert_eq!(vm.status.phase, "VIRTUAL_MACHINE_PHASE_RUNNING");
        assert!(!vm.status.ip_predicted);
    }

    #[test]
    fn parses_a_snapshot_list() {
        let raw = r#"{"snapshots":[{"name":"nightly","includes_memory":true,"state":"running"}]}"#;
        let list: SnapshotList = serde_json::from_str(raw).unwrap();
        assert_eq!(list.snapshots[0].name, "nightly");
        assert!(list.snapshots[0].includes_memory);
    }

    #[test]
    fn create_body_sends_int64_as_string_and_omits_namespace() {
        let req = VmCreate {
            name: "web".into(),
            spec: VmSpec {
                image: "ubuntu.qcow2".into(),
                vcpus: 2,
                memory_bytes: 2_147_483_648,
                disk_bytes: 10_737_418_240,
                networks: vec![VmNetworkAttachment {
                    network: "ingress".into(),
                    ipv4_address: String::new(),
                }],
                provider: String::new(),
            },
        };
        let v = serde_json::to_value(&req).unwrap();
        // int64 como STRING (proto3 JSON); o namespace NÃO vai no corpo.
        assert_eq!(v["spec"]["memory_bytes"], serde_json::json!("2147483648"));
        assert_eq!(v["spec"]["disk_bytes"], serde_json::json!("10737418240"));
        assert_eq!(v["spec"]["vcpus"], serde_json::json!(2));
        assert!(v.get("namespace").is_none());
        // ipv4_address vazio é omitido; provider vazio é omitido.
        assert!(v["spec"]["networks"][0].get("ipv4_address").is_none());
        assert!(v["spec"].get("provider").is_none());
    }

    #[test]
    fn create_body_accepts_int64_as_number_on_read_back() {
        // O invoke do Tauri entrega números JS; o DTO tem de os aceitar.
        let v = serde_json::json!({
            "name": "web",
            "spec": {"image": "u.qcow2", "vcpus": 1, "memory_bytes": 1024, "disk_bytes": 0}
        });
        let req: VmCreate = serde_json::from_value(v).unwrap();
        assert_eq!(req.spec.memory_bytes, 1024);
    }
}
