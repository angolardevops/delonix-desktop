//! As portas publicadas chegam ao `localhost` do Mac.
//!
//! No macOS o motor corre dentro de um convidado Linux, e uma porta publicada
//! é publicada LÁ. Medido a 2026-12-04 neste Mac, com o motor 0.2.1:
//!
//! ```text
//! container run -d -p 18080:80 nginx   → container port: 80/tcp -> 127.0.0.1:18080
//!   no convidado: curl 127.0.0.1:18080 → 200
//!   no Mac:       curl 127.0.0.1:18080 → 000
//! ```
//!
//! O que FALTA não é um caminho — o Mac alcança o convidado em 0,3 ms, e uma
//! porta publicada em `0.0.0.0` responde 200 do Mac pelo endereço do convidado
//! (`192.168.64.6` aqui). O que falta é o contrato que o Docker Desktop dá e as
//! pessoas têm nos dedos: **`localhost:<porta>`**. Esse endereço do convidado
//! vem por DHCP, muda, e nada o diz a ninguém.
//!
//! Este módulo fecha essa distância com um proxy TCP por porta: escuta em
//! `127.0.0.1:<porta>` no Mac e liga a `<convidado>:<porta>`. Não precisa de
//! chave, de ssh, nem de nada privado do cliente — só de duas leituras
//! públicas (`machine status` e `container ps -o json`).
//!
//! **O que NÃO faz, e diz porquê em vez de falhar calado:**
//!
//! * uma porta publicada só no loopback do convidado (o default do motor) não
//!   é alcançável pelo endereço do convidado — nenhum proxy do lado de fora a
//!   salva. Fica listada com o comando que a republica;
//! * UDP não é reencaminhado (isto é um proxy TCP);
//! * uma porta já ocupada no Mac não é roubada a quem a tem.
//!
//! Sem convidado (Linux, Windows) não há nada a reencaminhar: o motor é local
//! e a porta já está no `localhost` de quem a publicou. O plano sai vazio por
//! construção — não é preciso um `cfg`, basta não haver convidado.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;

use serde::Serialize;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// Um container como o `container ps -o json` o descreve, no mínimo de que
/// este módulo precisa. `ports` é a coluna do docker: vários separados por
/// vírgula, cada um `<ip>:<porta>-><alvo>/<proto>`.
#[derive(Debug, Clone)]
pub struct Listed {
    pub name: String,
    pub status: String,
    pub ports: String,
}

/// Uma porta que VAI ser reencaminhada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Want {
    /// A porta no Mac E no convidado — é a mesma, porque é isso que torna o
    /// `localhost:<porta>` igual ao que a pessoa escreveu no `-p`.
    pub port: u16,
    pub container: String,
    pub container_port: u16,
}

/// Uma porta que NÃO vai, com a razão dita ao utilizador.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Skip {
    pub container: String,
    pub spec: String,
    pub reason: String,
}

/// O endereço do convidado, lido do texto de `delonix machine status`.
///
/// Não há saída de máquina (`-o json` é recusado pelo `machine status` e pelo
/// `machine ls`, medido), por isso lê-se a linha `Address:`. Só devolve algo se
/// o convidado estiver a correr: um endereço de um convidado em baixo é um
/// alvo que não atende, e um proxy para lá seria pior que nenhum.
pub fn guest_address(status: &str) -> Option<IpAddr> {
    let mut running = false;
    let mut addr = None;
    for line in status.lines() {
        let (k, v) = line.split_once(':')?;
        let (k, v) = (k.trim(), v.trim());
        match k {
            "State" => running = v.eq_ignore_ascii_case("running"),
            "Address" => addr = v.parse::<IpAddr>().ok(),
            _ => {}
        }
    }
    if running { addr } else { None }
}

/// Uma publicação, como a coluna do `ps` a escreve.
fn parse_one(spec: &str) -> Option<(IpAddr, u16, u16, String)> {
    let (host, rest) = spec.split_once("->")?;
    let (ip, hport) = host.rsplit_once(':')?;
    let (cport, proto) = match rest.split_once('/') {
        Some((c, p)) => (c, p.to_ascii_lowercase()),
        None => (rest, "tcp".to_string()),
    };
    Some((
        ip.trim().parse().ok()?,
        hport.trim().parse().ok()?,
        cport.trim().parse().ok()?,
        proto,
    ))
}

/// Decide, SEM tocar em sockets, o que é reencaminhável e o que não é.
///
/// Só containers a correr: o `status` do motor começa por `Up` quando está de
/// pé (`Up 19 hours`), e tudo o resto (`Exited (0)`, `Exited (unknown)`,
/// `Created`) não tem nada a atender.
pub fn plan(listed: &[Listed]) -> (Vec<Want>, Vec<Skip>) {
    let mut wants = Vec::new();
    let mut skips = Vec::new();
    for c in listed {
        if !c.status.starts_with("Up ") && c.status != "Up" {
            continue;
        }
        for spec in c.ports.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let Some((ip, hport, cport, proto)) = parse_one(spec) else {
                skips.push(Skip {
                    container: c.name.clone(),
                    spec: spec.to_string(),
                    reason: "publicação que não sei ler".into(),
                });
                continue;
            };
            if proto != "tcp" {
                skips.push(Skip {
                    container: c.name.clone(),
                    spec: spec.to_string(),
                    reason: format!("{} não é reencaminhado (isto é um proxy TCP)", proto.to_uppercase()),
                });
                continue;
            }
            if ip.is_loopback() {
                skips.push(Skip {
                    container: c.name.clone(),
                    spec: spec.to_string(),
                    reason: format!(
                        "publicada só no loopback do convidado — republique com -p 0.0.0.0:{hport}:{cport}"
                    ),
                });
                continue;
            }
            wants.push(Want { port: hport, container: c.name.clone(), container_port: cport });
        }
    }
    wants.sort_by_key(|w| w.port);
    wants.dedup_by_key(|w| w.port);
    (wants, skips)
}

struct Live {
    want: Want,
    task: JoinHandle<()>,
}

/// Os proxies vivos, um por porta. Estado de longa duração da app, no mesmo
/// molde dos `Streams`/`NodeLogs` que já lá estão.
#[derive(Default)]
pub struct Forwards {
    inner: Mutex<HashMap<u16, Live>>,
}

/// O que a UI mostra: o que está aberto e o que não abriu, com a razão.
#[derive(Debug, Default, Serialize)]
pub struct State {
    pub guest: Option<String>,
    pub open: Vec<Want>,
    pub skipped: Vec<Skip>,
}

impl Forwards {
    /// Abre o que falta, fecha o que sobra. Devolve as recusas que só se
    /// descobrem ao tentar (a porta já estar ocupada no Mac).
    pub async fn reconcile(&self, guest: IpAddr, wants: &[Want]) -> Vec<Skip> {
        let keep: Vec<u16> = wants.iter().map(|w| w.port).collect();
        // Fechar primeiro: liberta uma porta que mudou de container antes de a
        // tentarmos reabrir, em vez de a recusarmos por estar ocupada por nós.
        let drop_these: Vec<u16> = {
            let m = self.inner.lock().unwrap();
            m.keys().copied().filter(|p| !keep.contains(p)).collect()
        };
        for p in drop_these {
            if let Some(l) = self.inner.lock().unwrap().remove(&p) {
                l.task.abort();
            }
        }

        let mut refused = Vec::new();
        for w in wants {
            if self.inner.lock().unwrap().contains_key(&w.port) {
                continue;
            }
            let local: SocketAddr = ([127, 0, 0, 1], w.port).into();
            let listener = match TcpListener::bind(local).await {
                Ok(l) => l,
                Err(e) => {
                    refused.push(Skip {
                        container: w.container.clone(),
                        spec: format!("{}:{}", w.port, w.container_port),
                        reason: format!("a porta {} já está ocupada no Mac ({e})", w.port),
                    });
                    continue;
                }
            };
            let target = SocketAddr::new(guest, w.port);
            let task = tokio::spawn(async move {
                loop {
                    let Ok((mut client, _)) = listener.accept().await else { continue };
                    tokio::spawn(async move {
                        if let Ok(mut up) = TcpStream::connect(target).await {
                            let _ = tokio::io::copy_bidirectional(&mut client, &mut up).await;
                        }
                    });
                }
            });
            self.inner.lock().unwrap().insert(w.port, Live { want: w.clone(), task });
        }
        refused
    }

    pub fn open(&self) -> Vec<Want> {
        let mut v: Vec<Want> = self.inner.lock().unwrap().values().map(|l| l.want.clone()).collect();
        v.sort_by_key(|w| w.port);
        v
    }

    /// Fecha tudo. Usado quando deixa de haver convidado.
    pub fn close_all(&self) {
        let mut m = self.inner.lock().unwrap();
        for (_, l) in m.drain() {
            l.task.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(name: &str, status: &str, ports: &str) -> Listed {
        Listed { name: name.into(), status: status.into(), ports: ports.into() }
    }

    // O texto REAL do `delonix machine status` deste Mac, não uma amostra
    // inventada.
    const STATUS: &str = "Name:        default
State:       Running
Supervisor:  pid 56966
CPUs:        5
Memory:      4.0 GiB
MAC:         3e:c5:1d:a8:37:7a
Address:     192.168.64.6
Provisioned: yes
Engine:      delonix 0.2.1";

    #[test]
    fn o_endereco_do_convidado_sai_do_texto_real() {
        assert_eq!(guest_address(STATUS), Some("192.168.64.6".parse().unwrap()));
    }

    #[test]
    fn um_convidado_em_baixo_nao_da_endereco() {
        // Um alvo que não atende é pior que nenhum: o proxy aceitaria a ligação
        // no Mac e nunca responderia.
        let parado = STATUS.replace("State:       Running", "State:       Stopped");
        assert_eq!(guest_address(&parado), None);
    }

    #[test]
    fn a_publicacao_real_do_ps_e_lida() {
        // A forma medida: `0.0.0.0:18082->80/tcp`.
        let (w, s) = plan(&[c("gap3", "Up 3 seconds", "0.0.0.0:18082->80/tcp")]);
        assert_eq!(w, vec![Want { port: 18082, container: "gap3".into(), container_port: 80 }]);
        assert!(s.is_empty());
    }

    #[test]
    fn o_loopback_do_convidado_e_recusado_com_o_comando_que_o_resolve() {
        // É o DEFAULT do motor, por isso é o caso mais comum — e nenhum proxy
        // do lado de fora o alcança.
        let (w, s) = plan(&[c("web", "Up 19 hours", "127.0.0.1:8081->80/tcp")]);
        assert!(w.is_empty());
        assert_eq!(s.len(), 1);
        assert!(s[0].reason.contains("-p 0.0.0.0:8081:80"), "{}", s[0].reason);
    }

    #[test]
    fn udp_diz_que_nao_vai() {
        let (w, s) = plan(&[c("dns", "Up 1 hour", "0.0.0.0:5353->53/udp")]);
        assert!(w.is_empty());
        assert!(s[0].reason.contains("UDP"), "{}", s[0].reason);
    }

    #[test]
    fn um_container_parado_nao_tem_nada_a_atender() {
        for parado in ["Exited (0)", "Exited (unknown)", "Created", "Up"] {
            let (w, _) = plan(&[c("x", parado, "0.0.0.0:9000->80/tcp")]);
            if parado == "Up" {
                assert_eq!(w.len(), 1, "o motor também escreve `Up` sem duração");
            } else {
                assert!(w.is_empty(), "{parado} não devia ser reencaminhado");
            }
        }
    }

    #[test]
    fn varias_portas_e_varios_containers() {
        let (w, s) = plan(&[
            c("a", "Up 1 min", "0.0.0.0:8080->80/tcp, 0.0.0.0:8443->443/tcp"),
            c("b", "Up 2 min", "0.0.0.0:9000->3000/tcp"),
        ]);
        assert_eq!(w.iter().map(|x| x.port).collect::<Vec<_>>(), vec![8080, 8443, 9000]);
        assert!(s.is_empty());
    }

    #[test]
    fn uma_porta_que_dois_containers_reclamam_so_abre_uma_vez() {
        // Não pode acontecer no motor (ele recusa), mas se acontecer o plano
        // não pode pedir duas escutas na mesma porta.
        let (w, _) = plan(&[
            c("a", "Up 1 min", "0.0.0.0:8080->80/tcp"),
            c("b", "Up 1 min", "0.0.0.0:8080->80/tcp"),
        ]);
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn sem_portas_nao_ha_plano() {
        let (w, s) = plan(&[c("sem", "Up 5 min", "")]);
        assert!(w.is_empty() && s.is_empty());
    }

    #[test]
    fn uma_publicacao_ilegivel_e_dita_em_vez_de_ignorada() {
        let (w, s) = plan(&[c("x", "Up 1 min", "isto-nao-e-uma-porta")]);
        assert!(w.is_empty());
        assert_eq!(s.len(), 1);
        assert!(s[0].reason.contains("não sei ler"), "{}", s[0].reason);
    }
}
