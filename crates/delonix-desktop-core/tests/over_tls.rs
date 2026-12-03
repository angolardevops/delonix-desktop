//! O `NodeClient` REAL contra o nó falso, por **TCP com TLS mútuo**, sobre uma
//! ligação TCP real e um handshake real.
//!
//! **O que isto cobre e mais nada cobria.** O transporte `tcp://` do ADR-0096
//! não tinha teste ponta-a-ponta em plataforma NENHUMA. Os testes que havia
//! exerciam a leitura do endereço (`transport_from_addr`, puro) e a recusa sem
//! a feature — nenhum punha um certificado em disco, montava um
//! `ClientConfig`, apertava mão com um servidor e lia um recurso. Era o maior
//! buraco deste projecto, e o mais estranho de todos por ser o ÚNICO caminho
//! que um utilizador de Windows tem para um nó.
//!
//! **E corre no Windows**, que é metade do valor. Não tem `cfg(unix)`: o nó
//! falso deixou de o ter na raiz e o HTTP dele não está preso a um socket. Até
//! aqui o Windows corria os testes de unidade e ZERO testes de conformidade.
//!
//! **Os certificados nascem aqui e morrem aqui.** Um par commitado é um par que
//! vive para sempre e que qualquer um tem; e as chaves deste teste existem em
//! ficheiros dentro de um directório com guarda, que se apaga em qualquer
//! saída.
//!
//! **As duas CAs são DUAS, de propósito.** A CA do NÓ assina o servidor e é a
//! que o cliente afixa; a CA de CLIENTES assina o operador e é a que o servidor
//! verifica. O `TlsMaterial` avisa em comentário que trocá-las é o engano
//! fácil — e há aqui um caso que o comete, para o engano ter uma mensagem.
//!
//! **O que isto NÃO prova:** que um nó a sério aperta mão desta maneira. O
//! servidor do falso foi escrito da mesma leitura do contrato que fez o
//! cliente, e os dois concordarem é consistência, não evidência. O que fica
//! provado é que o cliente faz TLS mútuo a sério contra alguém que o exige.

#![cfg(feature = "tls")]

use std::path::{Path, PathBuf};

use delonix_desktop_core::{CoreError, NodeClient, TlsMaterial, Transport};

// --- certificados, emitidos no teste --------------------------------------

/// Uma autoridade: o certificado em PEM, e o que é preciso para ela assinar.
struct Autoridade {
    pem: String,
    params: rcgen::CertificateParams,
    chave: rcgen::KeyPair,
}

fn autoridade(nome: &str) -> Autoridade {
    let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("parâmetros da CA");
    params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    params.key_usages = vec![
        rcgen::KeyUsagePurpose::KeyCertSign,
        rcgen::KeyUsagePurpose::CrlSign,
    ];
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, nome);
    let chave = rcgen::KeyPair::generate().expect("chave da CA");
    let pem = params
        .self_signed(&chave)
        .expect("a CA assina-se a si própria")
        .pem();
    Autoridade { pem, params, chave }
}

/// Emite um par assinado por `ca`. Devolve `(certificado, chave)` em PEM.
///
/// O `uso` é explícito nos dois lados: o webpki exige `clientAuth` num
/// certificado de cliente, e deixá-lo em branco é contar com a tolerância de
/// quem verifica.
fn emitido_por(
    ca: &Autoridade,
    sans: &[&str],
    nome: &str,
    uso: rcgen::ExtendedKeyUsagePurpose,
) -> (String, String) {
    let sans: Vec<String> = sans.iter().map(|s| s.to_string()).collect();
    let mut params = rcgen::CertificateParams::new(sans).expect("parâmetros do par");
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, nome);
    params.extended_key_usages = vec![uso];
    let chave = rcgen::KeyPair::generate().expect("chave do par");
    let emissor = rcgen::Issuer::from_params(&ca.params, &ca.chave);
    let cert = params.signed_by(&chave, &emissor).expect("a CA assina");
    (cert.pem(), chave.serialize_pem())
}

fn escreve(dir: &Path, nome: &str, conteudo: &str) -> PathBuf {
    let caminho = dir.join(nome);
    std::fs::write(&caminho, conteudo).expect("escrever o material em disco");
    caminho
}

// --- o laboratório --------------------------------------------------------

/// O que um caso precisa: o directório com guarda, o nó a servir, e o cliente.
struct Lab {
    _dir: tempfile::TempDir,
    _no: delonix_fake_node::TlsRunning,
    cliente: NodeClient,
}

/// Monta o laboratório, com a possibilidade de estragar UMA peça de cada vez.
///
/// Os parâmetros existem para os casos negativos: cada um troca exactamente uma
/// coisa, e assim a razão de uma recusa é a que o nome do caso diz.
fn lab_com(
    san_do_servidor: &str,
    ca_que_o_cliente_afixa: Escolha,
    ca_que_assina_o_cliente: Escolha,
) -> Lab {
    let ca_do_no = autoridade("CA do no (falso)");
    let ca_de_clientes = autoridade("CA de clientes (falso)");

    let (servidor_pem, servidor_chave) = emitido_por(
        &ca_do_no,
        &[san_do_servidor],
        "no falso",
        rcgen::ExtendedKeyUsagePurpose::ServerAuth,
    );
    let assinante_do_cliente = match ca_que_assina_o_cliente {
        Escolha::CaDoNo => &ca_do_no,
        Escolha::CaDeClientes => &ca_de_clientes,
    };
    let (cliente_pem, cliente_chave) = emitido_por(
        assinante_do_cliente,
        &["operador.invalid"],
        "operador",
        rcgen::ExtendedKeyUsagePurpose::ClientAuth,
    );

    let no = delonix_fake_node::serve_tls(
        servidor_pem.as_bytes(),
        servidor_chave.as_bytes(),
        ca_de_clientes.pem.as_bytes(),
    )
    .expect("pôr o nó falso a servir TLS");

    let dir = tempfile::tempdir().expect("directório temporário");
    let afixada = match ca_que_o_cliente_afixa {
        Escolha::CaDoNo => &ca_do_no.pem,
        Escolha::CaDeClientes => &ca_de_clientes.pem,
    };
    let tls = TlsMaterial {
        ca: escreve(dir.path(), "node-ca.crt", afixada),
        cert: escreve(dir.path(), "client.crt", &cliente_pem),
        key: escreve(dir.path(), "client.key", &cliente_chave),
    };
    let cliente = NodeClient::with_transport(Transport::Tcp {
        host: "127.0.0.1".to_string(),
        port: no.port(),
        tls,
    });

    Lab {
        _dir: dir,
        _no: no,
        cliente,
    }
}

#[derive(Clone, Copy)]
enum Escolha {
    CaDoNo,
    CaDeClientes,
}

/// O laboratório como deve ser: tudo certo, para o caminho feliz.
fn lab() -> Lab {
    lab_com("127.0.0.1", Escolha::CaDoNo, Escolha::CaDeClientes)
}

// --- o caminho feliz ------------------------------------------------------

#[test]
fn o_cliente_le_o_no_inteiro_por_tcp_com_tls_mutuo() {
    // O caso que não existia em plataforma nenhuma: um handshake mútuo a sério
    // e o cliente a ler o contrato por cima dele.
    let lab = lab();
    let c = &lab.cliente;

    let raiz = c.api_root().expect("GET /v1 por TLS");
    assert_eq!(raiz.api_version, "delonix.node.v1");
    assert!(raiz.serves("operations"), "a raiz anuncia o que serve");

    let no = c.node_info().expect("GET /v1/node por TLS");
    assert_eq!(no.engine_version, "0.0-fake");

    let lista = c.vms().expect("a colecção por TLS");
    assert_eq!(lista.virtual_machines.len(), 2);
}

#[test]
fn uma_mutacao_e_a_sua_operacao_tambem_atravessam_o_tls() {
    // Não basta ler: o POST com corpo e o acompanhamento da operação têm o seu
    // próprio caminho no cliente, e é por cima do mesmo canal cifrado.
    let lab = lab();
    let c = &lab.cliente;

    let op = c.vm_stop("web").expect("POST :stop por TLS");
    assert_eq!(op.state, "OPERATION_STATE_RUNNING");
    assert_eq!(op.target, "VirtualMachine/default/web");

    let fim = c.operation(&op.id).expect("GET da operação por TLS");
    assert_eq!(fim.state, "OPERATION_STATE_SUCCEEDED");
    assert_eq!(
        c.vm("web").expect("depois").status.phase,
        "VIRTUAL_MACHINE_PHASE_STOPPED"
    );
}

#[test]
fn o_endereco_que_isto_mostra_nao_leva_nada_de_secreto() {
    // O `display` de um transporte aparece em mensagens de erro e em logs. Os
    // caminhos das chaves não têm de estar lá.
    let lab = lab();
    let visto = lab.cliente.transport().display();
    assert!(visto.starts_with("tcp://127.0.0.1:"), "{visto}");
    assert!(!visto.contains("client.key"), "{visto}");
    assert!(lab.cliente.socket().is_none(), "um nó TCP não tem socket");
}

// --- as recusas, que são o que faz o «mútuo» valer algo -------------------

/// Um handshake recusado não chega a ser um pedido: o TLS recusa na primeira
/// escrita. Exige-se a variante `Tls`, o ENDEREÇO e a razão.
///
/// Medido antes de isto ser possível: as três recusas vinham como
/// `CoreError::Io`, com a razão do rustls lá dentro e sem o endereço em
/// nenhum sítio. Numa UI com mais de um nó, é um erro que não diz contra quem.
fn razao_da_recusa(e: CoreError) -> String {
    match e {
        CoreError::Tls { endpoint, detail } => {
            assert!(
                endpoint.starts_with("tcp://127.0.0.1:"),
                "a recusa tem de dizer contra QUEM: {endpoint}"
            );
            assert!(
                !detail.is_empty(),
                "uma recusa sem razão nenhuma manda procurar às cegas"
            );
            detail
        }
        outro => panic!("esperava Tls com o endereço, veio {outro}"),
    }
}

#[test]
fn um_cliente_assinado_por_outra_ca_e_recusado_pelo_no() {
    // É isto que «mútuo» quer dizer. Sem esta recusa, o TLS protegia o canal e
    // não dizia nada sobre QUEM está do outro lado.
    let lab = lab_com("127.0.0.1", Escolha::CaDoNo, Escolha::CaDoNo);
    let erro = lab
        .cliente
        .api_root()
        .expect_err("o nó tem de recusar um cliente que ele não conhece");
    let razao = razao_da_recusa(erro);
    assert!(
        razao.to_lowercase().contains("certificate")
            || razao.to_lowercase().contains("handshake")
            || razao.to_lowercase().contains("unknown")
            || razao.to_lowercase().contains("alert"),
        "a razão tem de falar do certificado: {razao}"
    );
}

#[test]
fn um_no_assinado_por_outra_ca_e_recusado_pelo_cliente() {
    // O outro sentido: o cliente afixa a CA do nó, e um servidor que ela não
    // assinou não serve — é o que impede alguém no caminho de se passar por nó.
    let lab = lab_com("127.0.0.1", Escolha::CaDeClientes, Escolha::CaDeClientes);
    let erro = lab
        .cliente
        .api_root()
        .expect_err("o cliente tem de recusar um nó que não é o que afixou");
    let razao = razao_da_recusa(erro).to_lowercase();
    assert!(
        razao.contains("certificate") || razao.contains("issuer") || razao.contains("unknown"),
        "a razão tem de dizer que o emissor não é conhecido: {razao}"
    );
}

#[test]
fn um_no_com_o_san_errado_e_recusado_mesmo_vindo_da_ca_certa() {
    // Assinado pela CA certa e ainda assim não serve: o nome por que se chegou
    // tem de estar no certificado. É o que impede um nó legítimo de ser usado
    // no lugar de outro.
    let lab = lab_com("127.0.0.2", Escolha::CaDoNo, Escolha::CaDeClientes);
    let erro = lab
        .cliente
        .api_root()
        .expect_err("um certificado válido para outro endereço não serve");
    let razao = razao_da_recusa(erro).to_lowercase();
    assert!(
        razao.contains("name") || razao.contains("certificate"),
        "a razão tem de falar do nome: {razao}"
    );
}

#[test]
fn uma_ca_sem_certificados_e_recusada_antes_de_ligar() {
    // Fail-closed, e com o CAMINHO na mensagem: um `ClientConfig` sem âncoras
    // aceitaria qualquer nó que atendesse, por isso isto não pode degradar.
    let dir = tempfile::tempdir().expect("directório");
    let ca_de_clientes = autoridade("CA de clientes (falso)");
    let (cliente_pem, cliente_chave) = emitido_por(
        &ca_de_clientes,
        &["operador.invalid"],
        "operador",
        rcgen::ExtendedKeyUsagePurpose::ClientAuth,
    );
    let vazia = escreve(dir.path(), "node-ca.crt", "");
    let c = NodeClient::with_transport(Transport::Tcp {
        host: "127.0.0.1".to_string(),
        port: 1,
        tls: TlsMaterial {
            ca: vazia.clone(),
            cert: escreve(dir.path(), "client.crt", &cliente_pem),
            key: escreve(dir.path(), "client.key", &cliente_chave),
        },
    });
    match c.api_root().expect_err("tinha de falhar") {
        CoreError::Tls { endpoint, detail } => {
            assert!(endpoint.contains("127.0.0.1"), "{endpoint}");
            assert!(
                detail.contains(&vazia.display().to_string()),
                "a mensagem tem de trazer o caminho: {detail}"
            );
            assert!(
                detail.contains("sem CA afixada"),
                "e dizer o que isso significaria: {detail}"
            );
        }
        outro => panic!("esperava Tls, veio {outro}"),
    }
}

// --- o lado do nó também falha fechado -----------------------------------

#[test]
fn um_no_sem_ca_de_clientes_recusa_se_a_montar_em_vez_de_aceitar_todos() {
    // O espelho do caso de cima, do outro lado do canal: um servidor sem CA de
    // clientes não pode arrancar «sem verificação», porque um nó que aceita
    // qualquer cliente é um nó sem autenticação nenhuma na rede em que estiver.
    //
    // Afirma-se a RAZÃO e não só o erro: sem esta verificação o rustls recusa
    // por conta própria (não tem âncoras), mas com uma mensagem que não diz o
    // que a configuração significaria.
    let ca_do_no = autoridade("CA do no (falso)");
    let (servidor_pem, servidor_chave) = emitido_por(
        &ca_do_no,
        &["127.0.0.1"],
        "no falso",
        rcgen::ExtendedKeyUsagePurpose::ServerAuth,
    );
    let erro =
        delonix_fake_node::serve_tls(servidor_pem.as_bytes(), servidor_chave.as_bytes(), b"")
            .expect_err("um nó sem CA de clientes não pode servir");
    let texto = erro.to_string();
    assert!(
        texto.contains("qualquer cliente serviria"),
        "a razão tem de dizer o que a configuração significaria: {texto}"
    );
}

#[test]
fn um_no_sem_par_proprio_recusa_se_a_montar() {
    // E sem certificado de servidor não há nada para apresentar. Falha ao
    // montar, com a razão, em vez de ficar a escutar e a falhar em cada
    // handshake — onde a razão chegaria ao cliente e não a quem configurou.
    let ca_de_clientes = autoridade("CA de clientes (falso)");
    let erro = delonix_fake_node::serve_tls(b"", b"", ca_de_clientes.pem.as_bytes())
        .expect_err("um nó sem par próprio não pode servir");
    assert!(erro.to_string().contains("nenhum certificado"), "{erro}");
}
