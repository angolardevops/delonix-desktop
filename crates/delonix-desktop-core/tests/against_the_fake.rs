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
//! E, desde que o falso tem estado, cobre também COMPORTAMENTO e não só o fio:
//! uma mutação devolve uma operação e não o recurso mudado, o recurso só muda
//! quando a operação assenta, e pedir o estado em que já se está não é erro.
//! Essa é a forma do motor — uma mutação responde com uma `Operation` e o
//! trabalho acontece depois —, e era precisamente o que respostas enlatadas não
//! conseguiam medir.
//!
//! O que NÃO cobre: como um motor a sério se comporta. As respostas do falso
//! foram escritas à mão a partir da mesma leitura do contrato que fez o
//! cliente, e os dois concordarem é consistência, não evidência.
//!
//! E o que continua a NÃO ter cobertura nenhuma, dito aqui em vez de
//! desaparecer: **cancelar** uma operação (não tenho nenhuma captura de um nó a
//! sério que mostre a rota), os **eventos** de uma mutação (o `WatchEvents` do
//! nó responde UNIMPLEMENTED), um **apagar com `--force`** (o `vm_delete` do
//! cliente não tem o parâmetro) e a regra «desconhecido nunca é zero» do
//! `used_bytes` de um volume (as leituras de volume do cliente devolvem JSON
//! cru, por isso não há tipo onde a distinção se possa perder).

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
    assert_eq!(op.state, "OPERATION_STATE_SUCCEEDED");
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

// --- Comportamento: o que só se pode medir com um falso COM estado ----------

#[test]
fn uma_paragem_e_uma_operacao_que_ainda_nao_acabou() {
    // Uma mutação com trabalho por fazer não devolve o recurso mudado: devolve
    // uma operação A CORRER. Ler isto como "feito" é a forma mais silenciosa de
    // errar o modelo do motor, porque um `Operation` tem todos os campos com
    // `#[serde(default)]` e nada estoura.
    let (_fake, c) = fake();
    let op = c.vm_stop("web").expect("POST :stop");
    assert_eq!(
        op.state, "OPERATION_STATE_RUNNING",
        "a paragem tem trabalho, não está feita"
    );
    assert_eq!(op.verb, "stop");
    assert_eq!(
        op.target, "VirtualMachine/default/web",
        "a operação diz em QUEM está a trabalhar, qualificado"
    );
    assert!(!op.id.is_empty(), "sem id não há como acompanhar");
}

#[test]
fn a_vm_so_muda_depois_de_a_operacao_assentar() {
    // O caso central, e o que nenhuma resposta enlatada conseguia dar: a
    // mutação, o recurso AINDA por mudar, a operação a assentar, e só então o
    // recurso mudado. É a sequência que a UI tem de saber fazer.
    let (_fake, c) = fake();
    assert_eq!(
        c.vm("web").expect("antes").status.phase,
        "VIRTUAL_MACHINE_PHASE_RUNNING"
    );

    let op = c.vm_stop("web").expect("POST :stop");
    assert_eq!(op.state, "OPERATION_STATE_RUNNING");

    // Entre a mutação e o fim do trabalho, o recurso é o de antes. Quem lesse
    // aqui e acreditasse mostraria à pessoa um estado que ainda não aconteceu.
    assert_eq!(
        c.vm("web").expect("no meio").status.phase,
        "VIRTUAL_MACHINE_PHASE_RUNNING",
        "o trabalho ainda não acabou, a fase não pode ter mudado"
    );

    let fim = c.operation(&op.id).expect("GET da operação");
    assert_eq!(fim.id, op.id, "é a MESMA operação, não outra qualquer");
    assert_eq!(fim.state, "OPERATION_STATE_SUCCEEDED");

    let depois = c.vm("web").expect("depois");
    assert_eq!(depois.status.phase, "VIRTUAL_MACHINE_PHASE_STOPPED");
    assert!(
        depois.status.ip_addresses.is_empty(),
        "uma VM parada não tem endereço: {:?}",
        depois.status.ip_addresses
    );
}

#[test]
fn arrancar_uma_vm_que_ja_corre_nao_e_erro() {
    // Idempotência. Pedir o estado em que já se está é uma operação sem
    // trabalho — nasce feita —, e NÃO um conflito: quem reconcilia chama isto
    // às cegas, e um erro aqui obrigava-o a perguntar primeiro.
    let (_fake, c) = fake();
    let op = c
        .vm_start("web")
        .expect("arrancar o que já corre não é erro");
    assert_eq!(
        op.state, "OPERATION_STATE_SUCCEEDED",
        "não havia trabalho a fazer"
    );
    assert_eq!(
        c.vm("web").expect("depois").status.phase,
        "VIRTUAL_MACHINE_PHASE_RUNNING",
        "e não mexeu em nada"
    );
}

#[test]
fn parar_uma_vm_ja_parada_nao_e_erro() {
    // O outro lado do mesmo, que é o que falta quando só se testa um.
    let (_fake, c) = fake();
    let op = c
        .vm_stop("db")
        .expect("parar o que já está parado não é erro");
    assert_eq!(op.state, "OPERATION_STATE_SUCCEEDED");
    assert_eq!(
        c.vm("db").expect("depois").status.phase,
        "VIRTUAL_MACHINE_PHASE_STOPPED"
    );
}

#[test]
fn arrancar_uma_vm_parada_da_lhe_fase_e_endereco() {
    // A transição no outro sentido, e com o endereço a aparecer só no fim: uma
    // VM que arranca não tem IP no instante do pedido.
    let (_fake, c) = fake();
    let antes = c.vm("db").expect("antes");
    assert_eq!(antes.status.phase, "VIRTUAL_MACHINE_PHASE_STOPPED");
    assert!(antes.status.ip_addresses.is_empty());

    let op = c.vm_start("db").expect("POST :start");
    assert_eq!(op.state, "OPERATION_STATE_RUNNING");
    c.operation(&op.id).expect("acompanhar até ao fim");

    let depois = c.vm("db").expect("depois");
    assert_eq!(depois.status.phase, "VIRTUAL_MACHINE_PHASE_RUNNING");
    assert_eq!(
        depois.status.ip_addresses.len(),
        1,
        "uma VM a correr tem endereço: {:?}",
        depois.status.ip_addresses
    );
}

#[test]
fn uma_mutacao_numa_vm_que_nao_existe_diz_qual() {
    // O 404 que já havia era de uma LEITURA. Uma mutação tem o seu caminho
    // próprio no cliente (POST com corpo), e tem de trazer o mesmo problema
    // com o nome lá dentro — senão o erro manda procurar sem dizer onde.
    let (_fake, c) = fake();
    match c.vm_start("fantasma").expect_err("tinha de falhar") {
        CoreError::Http { status, detail } => {
            assert_eq!(status, 404);
            assert!(
                detail.contains("no such virtualmachine: fantasma"),
                "o problema tem de nomear a VM: {detail}"
            );
        }
        other => panic!("esperava Http, veio {other}"),
    }
}

#[test]
fn uma_operacao_que_nao_existe_e_404_e_nao_uma_operacao_vazia() {
    // Todos os campos de `Operation` têm `#[serde(default)]`, por isso um 200
    // com `{}` desserializava para uma operação de campos vazios SEM erro
    // nenhum — e `state: ""` não é "a correr" nem "feita", é mentira. Um id
    // que não existe tem de continuar a ser um 404.
    let (_fake, c) = fake();
    match c
        .operation("op-que-nunca-existiu")
        .expect_err("tinha de falhar")
    {
        CoreError::Http { status, detail } => {
            assert_eq!(status, 404);
            assert!(
                detail.contains("no such operation: op-que-nunca-existiu"),
                "{detail}"
            );
        }
        other => panic!("esperava Http, veio {other}"),
    }
}

#[test]
fn duas_mutacoes_dao_duas_operacoes_e_nao_a_mesma() {
    // Um falso que devolvesse sempre o mesmo id passaria todos os casos de
    // cima e não serviria para acompanhar nada: quem seguisse a segunda
    // operação estaria a ler a primeira.
    let (_fake, c) = fake();
    let a = c.vm_stop("web").expect("primeira");
    let b = c.vm_start("db").expect("segunda");
    assert_ne!(a.id, b.id, "duas operações, dois ids");
    assert_eq!(a.verb, "stop");
    assert_eq!(b.verb, "start");
}

/// Fala HTTP à mão contra o socket do falso, porque há coisas que o cliente
/// descarta e que por isso não têm quem as veja do lado dele.
fn pedido_cru(socket: &std::path::Path, pedido: &str) -> String {
    use std::io::{Read, Write};
    let mut s = std::os::unix::net::UnixStream::connect(socket).expect("ligar ao falso");
    s.write_all(pedido.as_bytes()).expect("escrever o pedido");
    s.flush().expect("esvaziar");
    let mut resposta = String::new();
    s.read_to_string(&mut resposta).expect("ler a resposta");
    resposta
}

#[test]
fn uma_mutacao_com_trabalho_responde_202_e_diz_onde_se_acompanha() {
    // O `NodeClient` devolve o tipo e mais nada: descarta o estado HTTP e os
    // cabeçalhos. Por isso o 202 e o `Location` não têm quem os veja através
    // dele — e isto não é hipótese: apaguei a escrita do cabeçalho no servidor
    // para ver quem reclamava, e NINGUÉM reclamou. Os outros treze casos
    // passaram todos. Este é o único que olha para o fio.
    let (fake, _c) = fake();
    let com_trabalho = pedido_cru(
        fake.socket(),
        "POST /v1/namespaces/default/virtualmachines/web:stop HTTP/1.1\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
    );
    assert!(
        com_trabalho.starts_with("HTTP/1.1 202 Accepted"),
        "uma mutação com trabalho é aceite, não concluída: {com_trabalho}"
    );
    assert!(
        com_trabalho.contains("Location: /v1/operations/op-fake-0001"),
        "um 202 sem Location não diz onde se acompanha: {com_trabalho}"
    );

    // E o outro lado: sem trabalho a fazer não há nada para ir acompanhar, por
    // isso responde 200 e NÃO manda ninguém a sítio nenhum.
    let sem_trabalho = pedido_cru(
        fake.socket(),
        "POST /v1/namespaces/default/virtualmachines/web:start HTTP/1.1\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
    );
    assert!(
        sem_trabalho.starts_with("HTTP/1.1 200 OK"),
        "{sem_trabalho}"
    );
    assert!(
        !sem_trabalho.contains("Location:"),
        "não há operação a acompanhar, não devia haver Location: {sem_trabalho}"
    );
}
