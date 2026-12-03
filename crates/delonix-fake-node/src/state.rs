//! A máquina de estados do nó falso: decide a resposta a cada pedido, e é a
//! única coisa aqui que muda ao longo de uma sessão.
//!
//! Está num módulo só dela, e sem socket nenhum à vista, pelo mesmo motivo que
//! o reconciliador do motor é puro: os casos que importam — uma paragem a mudar
//! a fase, uma operação a assentar, arrancar o que já corre — provam-se como
//! dados, sem precisar de uma ligação.
//!
//! **Zero dependências, de propósito.** O JSON é escrito à mão como já era
//! antes de haver estado: usar um serializador aqui obrigaria o falso a
//! conhecer os tipos de alguém, e o valor dele vem precisamente de não os
//! conhecer. Os nomes dos campos são os do proto, em `snake_case` — ver o
//! cabeçalho do `lib.rs` para a razão, que não é estética.
//!
//! **A ficção que isto tem, dita onde se paga:** uma operação com trabalho
//! assenta na PRIMEIRA leitura dela, e é nesse instante que o recurso muda. Um
//! nó a sério assenta quando o trabalho acaba, e ninguém lhe pergunta para isso
//! acontecer. Amarrar o assentar à leitura é o que torna o caminho de
//! acompanhamento determinista — um teste segue a operação até ao fim sem um
//! único `sleep`, e sem corrida.

use std::fmt::Write as _;

/// As fases de uma VM, nos nomes que o proto publica.
const FASE_A_CORRER: &str = "VIRTUAL_MACHINE_PHASE_RUNNING";
const FASE_PARADA: &str = "VIRTUAL_MACHINE_PHASE_STOPPED";

/// Os estados de uma operação, nos nomes que o proto publica.
///
/// **Com o prefixo `OPERATION_STATE_`, e isso é MEDIDO.** Até 2026-12-03 estas
/// constantes diziam `RUNNING` e `SUCCEEDED` — as palavras que o motor usa no
/// ADR-0042 para descrever o que escreve no registo —, e os testes afirmavam
/// essa forma. Contra um `delonix-node-api` a sério (0.2.1, commit 9f8745b70),
/// uma criação de volume devolveu:
///
/// ```text
/// {"id":"op-428e8e3b86900814", … ,"state":"OPERATION_STATE_SUCCEEDED", … }
/// ```
///
/// Ou seja: todos os testes passavam contra este falso e NENHUM passaria
/// contra um nó verdadeiro. É exactamente o que o cabeçalho deste crate avisa
/// — os dois concordarem é consistência, não evidência — e o mais revelador é
/// que as fases de VM já usavam a forma com prefixo desde o início; só as
/// operações levaram a forma nua.
///
/// Ver `reports/2026-12-03-validacao-contra-no-real.md`.
const OP_A_CORRER: &str = "OPERATION_STATE_RUNNING";
const OP_FEITA: &str = "OPERATION_STATE_SUCCEEDED";

/// A resposta a um pedido. O `location` existe porque uma mutação que ainda
/// tem trabalho responde 202 e diz ONDE se acompanha — e um 202 sem esse
/// cabeçalho é um 202 que não serve para nada.
pub struct Reply {
    pub status: u16,
    pub body: String,
    pub location: Option<String>,
}

impl Reply {
    fn ok(body: String) -> Self {
        Self {
            status: 200,
            body,
            location: None,
        }
    }

    fn aceite(body: String, location: String) -> Self {
        Self {
            status: 202,
            body,
            location: Some(location),
        }
    }

    /// Um problema no formato RFC 9457, que é o que o cliente promete anexar
    /// ao erro em vez de deixar um erro sem assunto.
    fn problema(status: u16, titulo: &str, detalhe: &str) -> Self {
        let mut body = String::new();
        let _ = write!(
            body,
            r#"{{"type":"about:blank","title":"{titulo}","status":{status},"detail":"{}"}}"#,
            escapa(detalhe)
        );
        Self {
            status,
            body,
            location: None,
        }
    }

    fn nao_existe(que: &str, nome: &str) -> Self {
        Self::problema(404, "Not Found", &format!("no such {que}: {nome}"))
    }
}

/// Escapa o que vai para dentro de uma string JSON.
///
/// Os nomes vêm do CAMINHO de um pedido, por isso podem trazer qualquer coisa:
/// sem isto, um pedido a `…/virtualmachines/a"b` partia o JSON da resposta e o
/// cliente lia-o como protocolo partido — um erro verdadeiro pela razão errada.
fn escapa(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

/// Uma VM do falso.
struct Vm {
    nome: String,
    a_correr: bool,
    ips: Vec<String>,
}

impl Vm {
    fn json(&self) -> String {
        let ips = self
            .ips
            .iter()
            .map(|i| format!("\"{}\"", escapa(i)))
            .collect::<Vec<_>>()
            .join(",");
        format!(
            r#"{{"meta":{{"name":"{nome}","namespace":"default"}},"status":{{"phase":"{fase}","ip_addresses":[{ips}],"ip_predicted":false}}}}"#,
            nome = escapa(&self.nome),
            fase = if self.a_correr {
                FASE_A_CORRER
            } else {
                FASE_PARADA
            },
        )
    }
}

/// O que uma operação vai fazer ao assentar.
#[derive(Clone, Copy, PartialEq)]
enum Efeito {
    /// Nada: o recurso já estava como se pediu. A operação nasce feita.
    Nenhum,
    Arrancar,
    Parar,
}

struct Operacao {
    id: String,
    alvo: String,
    verbo: &'static str,
    feita: bool,
    efeito: Efeito,
}

impl Operacao {
    /// O alvo, qualificado como `Kind/namespace/nome`.
    ///
    /// **Inferido de uma medição, e não medido para VMs.** Contra um nó a sério
    /// o alvo de uma criação de volume veio `Volume/default/validacao-dlx`, e
    /// não um nome nu — era isso que este falso emitia, e que um teste
    /// afirmava. Para VMs não há forma medida, porque um nó a sério não serve
    /// `virtualmachines` hoje (a raiz dele não as anuncia); o que se aplica
    /// aqui é o PADRÃO do único caso que foi medido.
    fn alvo_qualificado(&self) -> String {
        format!("VirtualMachine/default/{}", self.alvo)
    }

    fn json(&self) -> String {
        format!(
            r#"{{"id":"{id}","state":"{estado}","target":"{alvo}","verb":"{verbo}","progress_message":"{msg}"}}"#,
            id = escapa(&self.id),
            estado = if self.feita { OP_FEITA } else { OP_A_CORRER },
            alvo = escapa(&self.alvo_qualificado()),
            verbo = self.verbo,
            msg = if self.feita {
                ""
            } else {
                "a decorrer no no falso"
            },
        )
    }
}

/// O estado do falso. Um por instância a servir, nunca global: cada teste tem
/// o seu, e por isso a primeira operação de um falso é sempre a `op-fake-0001`.
pub struct State {
    vms: Vec<Vm>,
    ops: Vec<Operacao>,
    proxima_op: u64,
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

impl State {
    /// O estado inicial: a `web` a correr com endereço, a `db` parada sem
    /// nenhum. A ORDEM conta — é a ordem em que a lista sai, e há um teste que
    /// espera a `web` primeiro.
    pub fn new() -> Self {
        Self {
            vms: vec![
                Vm {
                    nome: "web".to_string(),
                    a_correr: true,
                    ips: vec!["10.210.0.12".to_string()],
                },
                Vm {
                    nome: "db".to_string(),
                    a_correr: false,
                    ips: Vec::new(),
                },
            ],
            ops: Vec::new(),
            proxima_op: 1,
        }
    }

    fn vm(&self, nome: &str) -> Option<&Vm> {
        self.vms.iter().find(|v| v.nome == nome)
    }

    fn vm_mut(&mut self, nome: &str) -> Option<&mut Vm> {
        self.vms.iter_mut().find(|v| v.nome == nome)
    }

    /// Cria a operação e devolve a resposta à mutação: 202 com o sítio onde se
    /// acompanha quando há trabalho, 200 com ela já feita quando não há.
    fn mutacao(&mut self, alvo: &str, verbo: &'static str, efeito: Efeito) -> Reply {
        let id = format!("op-fake-{:04}", self.proxima_op);
        self.proxima_op += 1;
        let feita = efeito == Efeito::Nenhum;
        let op = Operacao {
            id: id.clone(),
            alvo: alvo.to_string(),
            verbo,
            feita,
            efeito,
        };
        let body = op.json();
        self.ops.push(op);
        if feita {
            Reply::ok(body)
        } else {
            Reply::aceite(body, format!("/v1/operations/{id}"))
        }
    }

    /// Lê uma operação, e é esta leitura que a faz assentar — ver a ficção
    /// declarada no cabeçalho deste ficheiro.
    fn le_operacao(&mut self, id: &str) -> Reply {
        let Some(i) = self.ops.iter().position(|o| o.id == id) else {
            return Reply::nao_existe("operation", id);
        };
        if !self.ops[i].feita {
            let (alvo, efeito) = (self.ops[i].alvo.clone(), self.ops[i].efeito);
            match efeito {
                Efeito::Arrancar => {
                    if let Some(vm) = self.vm_mut(&alvo) {
                        vm.a_correr = true;
                        // Empurra SEMPRE, sem perguntar se a lista está vazia.
                        // Uma `Efeito::Arrancar` só nasce de uma VM parada, e
                        // parar limpa os endereços, por isso a lista está
                        // sempre vazia aqui — a guarda era redundante. E sem
                        // ela um assentar repetido deixa a VM com DOIS
                        // endereços, o que um teste vê; com ela, assentar duas
                        // vezes não se notava, e foi assim que a mutação
                        // "ler a operação assenta-a outra vez" passou verde.
                        vm.ips.push("10.210.0.13".to_string());
                    }
                }
                Efeito::Parar => {
                    if let Some(vm) = self.vm_mut(&alvo) {
                        vm.a_correr = false;
                        vm.ips.clear();
                    }
                }
                Efeito::Nenhum => {}
            }
            self.ops[i].feita = true;
        }
        Reply::ok(self.ops[i].json())
    }

    /// A tabela de rotas. Uma linha por forma que o cliente tem de saber ler.
    pub fn respond(&mut self, method: &str, path: &str) -> Reply {
        // A raiz anuncia só o que este falso serve, como a de um nó a sério.
        if (method, path) == ("GET", "/v1") {
            return Reply::ok(
                r#"{"api_version":"delonix.node.v1","links":[{"rel":"virtualmachines","href":"/v1/namespaces/default/virtualmachines","method":"GET"},{"rel":"operations","href":"/v1/operations","method":"GET"}]}"#
                    .to_string(),
            );
        }
        if (method, path) == ("GET", "/v1/node") {
            return Reply::ok(
                r#"{"arch":"aarch64","rootless":true,"cgroup_driver":"cgroupfs","engine_version":"0.0-fake","hostname":"fake-node.invalid","supported_workload_types":["container","vm"]}"#
                    .to_string(),
            );
        }
        // Resposta sem corpo nenhum atrás do estado: o cliente tem de a ler
        // como protocolo partido, não como lista vazia.
        if (method, path) == ("GET", "/v1/truncado") {
            return Reply::ok(String::new());
        }

        const VMS: &str = "/v1/namespaces/default/virtualmachines";

        if (method, path) == ("GET", VMS) {
            let corpo = self.vms.iter().map(Vm::json).collect::<Vec<_>>().join(",");
            return Reply::ok(format!(r#"{{"virtual_machines":[{corpo}]}}"#));
        }

        // Criar: o falso não cria nada, e di-lo com o conflito que um nó daria
        // para um nome que já existe. Não lê o corpo, como antes de haver
        // estado — o que falta aqui é um `spec`, não um estado.
        if (method, path) == ("POST", VMS) {
            return Reply::problema(409, "Conflict", "virtualmachine web already exists");
        }

        if let Some(resto) = path.strip_prefix(&format!("{VMS}/")) {
            // `<nome>:<verbo>` numa mutação, `<nome>` sozinho numa leitura.
            let (nome, verbo) = match resto.split_once(':') {
                Some((n, v)) => (n, Some(v)),
                None => (resto, None),
            };
            return match (method, verbo) {
                ("GET", None) => match self.vm(nome) {
                    Some(vm) => Reply::ok(vm.json()),
                    None => Reply::nao_existe("virtualmachine", nome),
                },
                ("POST", Some(v @ ("start" | "stop"))) => {
                    let Some(vm) = self.vm(nome) else {
                        return Reply::nao_existe("virtualmachine", nome);
                    };
                    // Pedir o estado em que já se está não é erro: é uma
                    // operação sem trabalho, que nasce feita.
                    let efeito = match (v, vm.a_correr) {
                        ("start", false) => Efeito::Arrancar,
                        ("stop", true) => Efeito::Parar,
                        _ => Efeito::Nenhum,
                    };
                    let verbo = if v == "start" { "start" } else { "stop" };
                    self.mutacao(nome, verbo, efeito)
                }
                _ => Reply::problema(404, "Not Found", "o no falso nao serve esta rota"),
            };
        }

        if let Some(id) = path.strip_prefix("/v1/operations/") {
            if method == "GET" {
                return self.le_operacao(id);
            }
        }

        Reply::problema(404, "Not Found", "o no falso nao serve esta rota")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sem `serde` nos testes de propósito: a virtude deste crate é não ter uma
    /// única dependência, e uma de desenvolvimento continua a ser uma. O que há
    /// para afirmar aqui são strings.
    fn corpo(r: &Reply) -> &str {
        &r.body
    }

    #[test]
    fn uma_paragem_com_trabalho_pede_para_ser_acompanhada() {
        // O 202 e o `Location` não chegam ao cliente — ele descarta estado e
        // cabeçalhos. É aqui, e só aqui, que se podem afirmar.
        let mut s = State::new();
        let r = s.respond("POST", "/v1/namespaces/default/virtualmachines/web:stop");
        assert_eq!(r.status, 202);
        assert_eq!(r.location.as_deref(), Some("/v1/operations/op-fake-0001"));
        assert!(
            corpo(&r).contains(r#""state":"OPERATION_STATE_RUNNING""#),
            "{}",
            corpo(&r)
        );
    }

    #[test]
    fn arrancar_o_que_ja_corre_nasce_feito_e_nao_pede_nada() {
        // Uma operação sem trabalho responde 200 e SEM `Location`: não há nada
        // para ir acompanhar, e mandar lá alguém seria mandá-lo a nada.
        let mut s = State::new();
        let r = s.respond("POST", "/v1/namespaces/default/virtualmachines/web:start");
        assert_eq!(r.status, 200);
        assert!(r.location.is_none(), "não há o que acompanhar");
        assert!(
            corpo(&r).contains(r#""state":"OPERATION_STATE_SUCCEEDED""#),
            "{}",
            corpo(&r)
        );
    }

    #[test]
    fn e_a_leitura_da_operacao_que_faz_a_vm_mudar() {
        let mut s = State::new();
        s.respond("POST", "/v1/namespaces/default/virtualmachines/web:stop");
        let meio = s.respond("GET", "/v1/namespaces/default/virtualmachines/web");
        assert!(
            corpo(&meio).contains(FASE_A_CORRER),
            "o trabalho ainda não acabou: {}",
            corpo(&meio)
        );

        let op = s.respond("GET", "/v1/operations/op-fake-0001");
        assert_eq!(op.status, 200);
        assert!(corpo(&op).contains(r#""state":"OPERATION_STATE_SUCCEEDED""#));

        let fim = s.respond("GET", "/v1/namespaces/default/virtualmachines/web");
        assert!(corpo(&fim).contains(FASE_PARADA), "{}", corpo(&fim));
        assert!(
            corpo(&fim).contains(r#""ip_addresses":[]"#),
            "{}",
            corpo(&fim)
        );
    }

    #[test]
    fn assentar_uma_operacao_acontece_uma_vez_so() {
        // Assentar é uma vez só, e um cliente a fazer polling lê a mesma
        // operação muitas vezes.
        //
        // A primeira versão deste teste comparava só os dois CORPOS da
        // operação — e passava com o efeito a aplicar-se em todas as leituras,
        // porque o corpo da operação é igual nas duas. Medido: a mutação que
        // tirava a guarda do `feita` ficou VERDE. O que tem de se olhar é o
        // EFEITO, que é onde a repetição aparece.
        let mut s = State::new();
        s.respond("POST", "/v1/namespaces/default/virtualmachines/db:start");
        let um = s.respond("GET", "/v1/operations/op-fake-0001").body;
        let dois = s.respond("GET", "/v1/operations/op-fake-0001").body;
        assert_eq!(um, dois, "a operação lê-se igual das duas vezes");

        let vm = s
            .respond("GET", "/v1/namespaces/default/virtualmachines/db")
            .body;
        assert_eq!(
            vm.matches("10.210.0.13").count(),
            1,
            "um endereço e não dois: o efeito aplicou-se duas vezes: {vm}"
        );
    }

    #[test]
    fn os_ids_das_operacoes_nao_se_repetem() {
        let mut s = State::new();
        let a = s.respond("POST", "/v1/namespaces/default/virtualmachines/web:stop");
        let b = s.respond("POST", "/v1/namespaces/default/virtualmachines/db:start");
        assert!(corpo(&a).contains("op-fake-0001"), "{}", corpo(&a));
        assert!(corpo(&b).contains("op-fake-0002"), "{}", corpo(&b));
    }

    #[test]
    fn a_lista_sai_na_ordem_declarada_e_nao_por_ordem_alfabetica() {
        // Guardar as VMs num mapa ordenado punha a `db` antes da `web` e
        // quebrava um teste que já existia. A ordem é a declarada, e está aqui
        // afixada para o próximo que escolher a estrutura.
        let mut s = State::new();
        let r = s.respond("GET", "/v1/namespaces/default/virtualmachines");
        let web = corpo(&r).find(r#""name":"web""#).expect("tem a web");
        let db = corpo(&r).find(r#""name":"db""#).expect("tem a db");
        assert!(web < db, "a web vem primeiro: {}", corpo(&r));
    }

    #[test]
    fn um_nome_com_aspas_nao_parte_o_json_da_resposta() {
        // O nome vem do CAMINHO do pedido, por isso traz o que o cliente
        // escrever. Sem escape, as aspas partiam o JSON e o cliente lia
        // protocolo partido — um erro verdadeiro pela razão errada, que manda
        // procurar um bug de transporte que não existe.
        let mut s = State::new();
        let r = s.respond("GET", r#"/v1/namespaces/default/virtualmachines/a"b"#);
        assert_eq!(r.status, 404);
        assert!(
            corpo(&r).contains(r#"no such virtualmachine: a\"b"#),
            "as aspas têm de sair escapadas: {}",
            corpo(&r)
        );
        // E nenhuma aspa crua a mais: o corpo tem de fechar como JSON.
        assert!(corpo(&r).ends_with(r#""}"#), "{}", corpo(&r));
    }

    #[test]
    fn uma_rota_que_o_falso_nao_serve_e_404_com_problema() {
        let mut s = State::new();
        for (m, p) in [
            ("GET", "/v1/coisa-nenhuma"),
            ("DELETE", "/v1/namespaces/default/virtualmachines/web"),
            ("POST", "/v1/namespaces/default/virtualmachines/web:voar"),
            ("POST", "/v1/operations/op-fake-0001"),
        ] {
            let r = s.respond(m, p);
            assert_eq!(r.status, 404, "{m} {p} devia ser 404");
            assert!(corpo(&r).contains(r#""title":"Not Found""#), "{m} {p}");
        }
    }

    #[test]
    fn uma_operacao_que_nao_existe_diz_o_id_que_lhe_pediram() {
        let mut s = State::new();
        let r = s.respond("GET", "/v1/operations/op-fake-9999");
        assert_eq!(r.status, 404);
        assert!(
            corpo(&r).contains("no such operation: op-fake-9999"),
            "{}",
            corpo(&r)
        );
    }
}
