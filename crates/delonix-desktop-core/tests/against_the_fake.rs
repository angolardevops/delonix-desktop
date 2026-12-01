//! O `NodeClient` REAL, contra o nó falso, sobre um socket REAL.
//!
//! O que isto cobre e mais nada cobria: o transporte. Os testes dentro do
//! `node_client.rs` constroem rotas (concatenam strings) e lêem um JSON de
//! snapshots já em memória — nenhum escreve um pedido HTTP nem lê uma resposta.
//! Aqui o cliente liga-se, escreve, lê, e tem de decidir bem sobre o que
//! recebeu: 2xx vira tipo, não-2xx vira `CoreError::Http` com o problema
//! RFC 9457 anexado, e uma resposta truncada vira `CoreError::Protocol` em vez
//! de uma lista vazia.
//!
//! O que NÃO cobre: como um motor a sério se comporta. As respostas do falso
//! foram escritas à mão a partir da mesma leitura do contrato que fez o
//! cliente, e os dois concordarem é consistência, não evidência.

#![cfg(unix)]

use delonix_desktop_core::{CoreError, NodeClient};

/// Um cliente apontado a um falso só deste teste. O falso pára e apaga o
/// socket quando o `Running` é largado, inclusive se o teste rebentar.
fn fake() -> (delonix_fake_node::Running, NodeClient) {
    let running = delonix_fake_node::serve().expect("pôr o nó falso a servir");
    let client = NodeClient::new(running.socket());
    (running, client)
}

#[test]
fn le_a_raiz_e_sabe_o_que_o_no_serve() {
    let (_fake, c) = fake();
    let root = c.api_root().expect("GET /v1");
    assert_eq!(root.api_version, "delonix.node.v1");
    assert!(
        root.serves("virtualmachines"),
        "a raiz tem de anunciar o recurso"
    );
    assert!(!root.serves("coisa-que-nao-existe"));
}

#[test]
fn le_uma_lista_e_um_recurso() {
    let (_fake, c) = fake();
    let list = c.vms().expect("GET da colecção");
    assert_eq!(list.virtual_machines.len(), 2);
    assert_eq!(list.virtual_machines[0].meta.name, "web");

    let one = c.vm("web").expect("GET do recurso");
    assert_eq!(one.meta.name, "web");
    assert_eq!(one.meta.namespace, "default");
    assert_eq!(one.status.phase, "VIRTUAL_MACHINE_PHASE_RUNNING");
    assert_eq!(one.status.ip_addresses, vec!["10.210.0.12"]);
}

#[test]
fn um_post_com_corpo_devolve_a_operacao() {
    // Exercita o caminho com `Content-Length` e corpo escrito, que o GET não
    // toca: se o cliente escrevesse o corpo mal, ou não o escrevesse, o falso
    // ficaria à espera e isto bloqueava.
    let (_fake, c) = fake();
    let op = c.vm_start("web").expect("POST :start");
    assert_eq!(op.id, "op-fake-0001");
    assert_eq!(op.verb, "start");
    assert_eq!(op.state, "SUCCEEDED");
}

#[test]
fn um_404_traz_o_problema_rfc_9457_em_vez_de_um_erro_sem_assunto() {
    let (_fake, c) = fake();
    match c.vm("fantasma").expect_err("tinha de falhar") {
        CoreError::Http { status, detail } => {
            assert_eq!(status, 404);
            assert!(
                detail.contains("no such virtualmachine: fantasma"),
                "o corpo do problema tem de chegar ao erro: {detail}"
            );
        }
        other => panic!("esperava Http, veio {other}"),
    }
}

#[test]
fn um_409_e_um_conflito_e_nao_um_erro_generico() {
    let (_fake, c) = fake();
    match c
        .vm_create(&serde_json::from_str(r#"{"name":"web"}"#).unwrap())
        .expect_err("tinha de falhar")
    {
        CoreError::Http { status, detail } => {
            assert_eq!(status, 409);
            assert!(detail.contains("already exists"), "{detail}");
        }
        other => panic!("esperava Http, veio {other}"),
    }
}

#[test]
fn uma_resposta_truncada_e_protocolo_partido_e_nao_uma_lista_vazia() {
    // A distinção que importa: "o nó respondeu que não há nada" e "a resposta
    // veio partida" pedem coisas diferentes a quem está a ler. Um `Ok` com uma
    // lista vazia aqui seria a segunda a passar-se pela primeira.
    let (_fake, c) = fake();
    match c.get_raw("/v1/truncado").expect_err("tinha de falhar") {
        CoreError::Json(_) | CoreError::Protocol(_) => {}
        other => panic!("esperava Json ou Protocol, veio {other}"),
    }
}
