mod cli;
mod docker;
mod exec;
mod forward;
mod machine;
pub mod grpc;
#[cfg(target_os = "macos")]
mod menu;
mod node;
mod stream;

use cli::{CliResult, Risk};

/// Leitura com JSON: só comandos classificados como `READ`.
#[tauri::command]
async fn dlx_json(args: Vec<String>) -> Result<serde_json::Value, String> {
    match cli::classify(&args) {
        Some(Risk::Read) => {}
        _ => return Err(format!("não é um comando de leitura permitido: delonix {}", args.join(" "))),
    }
    let r = cli::exec(&args).await?;
    if !r.ok {
        return Err(if r.stderr.trim().is_empty() { format!("delonix saiu com código {}", r.code) } else { r.stderr });
    }
    serde_json::from_str(&r.stdout)
        .map_err(|e| format!("JSON inválido de `delonix {}`: {e}", args.join(" ")))
}

/// Reencaminha para o `localhost` do Mac as portas que o convidado publica.
///
/// Uma passagem completa: lê o convidado, lê os containers, abre o que falta e
/// fecha o que sobra. Idempotente — chamá-la duas vezes seguidas não mexe em
/// nada. Sem convidado (Linux, Windows, ou o convidado em baixo) fecha tudo e
/// devolve um estado vazio: lá o motor é local e a porta já está no
/// `localhost` de quem a publicou.
///
/// Devolve SEMPRE o estado, recusas incluídas — uma porta que não abriu com a
/// razão à frente vale mais que uma lista curta que parece saudável.
#[tauri::command]
async fn dlx_forward_sync(
    forwards: tauri::State<'_, forward::Forwards>,
) -> Result<forward::State, String> {
    let status = match cli::exec(&["machine".into(), "status".into()]).await {
        Ok(r) if r.ok => r.stdout,
        // Sem `machine` no CLI (Linux/Windows) ou sem convidado: não é um erro
        // a mostrar, é a ausência do problema.
        _ => {
            forwards.close_all();
            return Ok(forward::State::default());
        }
    };
    let Some(guest) = forward::guest_address(&status) else {
        forwards.close_all();
        return Ok(forward::State::default());
    };

    let ps = cli::exec(&["container".into(), "ps".into(), "-o".into(), "json".into()]).await?;
    if !ps.ok {
        return Err(if ps.stderr.trim().is_empty() {
            format!("`delonix container ps` saiu com código {}", ps.code)
        } else {
            ps.stderr
        });
    }
    #[derive(serde::Deserialize)]
    struct Row {
        #[serde(default)]
        name: String,
        #[serde(default)]
        status: String,
        #[serde(default)]
        ports: String,
    }
    let rows: Vec<Row> = serde_json::from_str(&ps.stdout)
        .map_err(|e| format!("JSON inválido de `delonix container ps`: {e}"))?;
    let listed: Vec<forward::Listed> = rows
        .into_iter()
        .map(|r| forward::Listed { name: r.name, status: r.status, ports: r.ports })
        .collect();

    let (wants, mut skipped) = forward::plan(&listed);
    skipped.extend(forwards.reconcile(guest, &wants).await);
    Ok(forward::State { guest: Some(guest.to_string()), open: forwards.open(), skipped })
}

/// O convidado Linux onde o motor corre (ver `machine.rs`).
///
/// Nunca lança por não haver convidado: isso é um ESTADO, não um erro, e a UI
/// precisa de o distinguir de «não consegui perguntar» para dizer a coisa
/// certa — «crie um» num caso, «este CLI não tem convidados» no outro.
#[tauri::command]
async fn dlx_machine_status() -> Result<machine::State, String> {
    match cli::exec(&["machine".into(), "status".into()]).await {
        Ok(r) if r.ok => Ok(machine::State { guest: machine::parse_status(&r.stdout), problem: None }),
        // Sem `machine` no CLI (Linux/Windows) ou sem convidado: o cliente
        // responde pelo stderr e sai mal. Nos dois casos não há convidado; o
        // que muda é se vale a pena explicar.
        Ok(r) => Ok(machine::State {
            guest: None,
            problem: (!r.stderr.trim().is_empty()).then(|| r.stderr.trim().to_string()),
        }),
        Err(e) => Ok(machine::State { guest: None, problem: Some(e) }),
    }
}

/// Liga ou desliga o socket Docker deste Mac (ver `docker.rs`).
///
/// O frontend só pode dizer SIM ou NÃO: a linha que corre no convidado é
/// FIXA, construída aqui em Rust (`docker::ensure_server_cmd`,
/// `docker::relay_cmd`), e nenhuma string vinda da UI lhe chega. Por isso não
/// passa pela tabela de risco do `cli.rs` — essa governa o que o frontend pode
/// PEDIR, e aqui não pede nada, escolhe um interruptor.
///
/// Falha com a RAZÃO em vez de um socket que não atende: sem convidado, sem
/// `socat` lá dentro, ou com o servidor a não subir, devolve o estado desligado
/// com o problema escrito.
#[tauri::command]
async fn dlx_docker_bridge(
    enable: bool,
    bridge: tauri::State<'_, docker::Bridge>,
) -> Result<docker::State, String> {
    if !enable {
        bridge.off();
        return Ok(bridge.state());
    }
    let bin = cli::bin();
    let run = |script: &'static str| {
        let bin = bin.clone();
        async move {
            tokio::process::Command::new(&bin)
                .args(["machine", "ssh", "--", "sh", "-lc", script])
                .output()
                .await
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        }
    };

    let probe = match run(docker::probe_socat_cmd()).await {
        Ok(o) => o,
        Err(e) => {
            return Ok(docker::State {
                problem: Some(format!("não cheguei ao convidado: {e}")),
                ..Default::default()
            })
        }
    };
    if !docker::guest_has_socat(&probe) {
        return Ok(docker::State {
            problem: Some("o convidado não tem `socat` — instale-o lá (`apt install socat`)".into()),
            ..Default::default()
        });
    }

    let ensure = docker::ensure_server_cmd();
    let out = tokio::process::Command::new(&bin)
        .args(["machine", "ssh", "--", "sh", "-lc", &ensure])
        .output()
        .await
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    if !docker::server_is_up(&out) {
        return Ok(docker::State {
            problem: Some(format!("o `serve docker-api` não subiu no convidado: {}", out.trim())),
            ..Default::default()
        });
    }

    let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) else {
        return Ok(docker::State { problem: Some("sem $HOME neste processo".into()), ..Default::default() });
    };
    match bridge.on(docker::mac_socket_path(&home), bin).await {
        Ok(s) => Ok(s),
        Err(e) => Ok(docker::State { problem: Some(e), ..Default::default() }),
    }
}

/// O estado do socket Docker, sem o ligar nem desligar.
#[tauri::command]
fn dlx_docker_state(bridge: tauri::State<'_, docker::Bridge>) -> docker::State {
    bridge.state()
}

/// Execução de uma ação. Disruptivas e destrutivas exigem `confirm = true`,
/// tal como as ferramentas do servidor MCP do engine.
#[tauri::command]
async fn dlx_run(args: Vec<String>, confirm: bool) -> Result<CliResult, String> {
    match cli::classify(&args) {
        None => Err(format!("comando não permitido na app: delonix {}", args.join(" "))),
        Some(r) if r.requires_confirm() && !confirm => Err(format!(
            "POLICY_DENIED: `delonix {}` é {:?} e precisa de confirmação",
            args.join(" "),
            r
        )),
        Some(_) => cli::exec(&args).await,
    }
}

/// Autentica num registry OCI. A password vem só por este caminho (stdin do
/// processo `image login --password-stdin`); NUNCA passa pelo argv de `dlx_run`.
/// A password não é registada em histórico, logs nem mensagens de erro.
#[tauri::command]
async fn dlx_login(registry: String, username: String, password: String) -> Result<CliResult, String> {
    cli::login(&registry, &username, &password).await
}

/// Classe de risco de um comando, para a UI decidir se mostra confirmação.
#[tauri::command]
fn dlx_risk(args: Vec<String>) -> Option<Risk> {
    cli::classify(&args)
}

/// kubectl de LEITURA contra o kubeconfig em cache de um cluster (ver nós, pods,
/// namespaces, logs). O engine 5.1.1 não tem `cluster kubectl` passthrough, por
/// isso corre o `kubectl` do sistema; o subcomando é REVALIDADO aqui como
/// só-leitura (`cli::kubectl_read_only`), nunca entrando pela allowlist genérica
/// do `dlx_run` (que permitiria kubectl destrutivo). Falha fechada.
#[tauri::command]
async fn dlx_kubectl(cluster: String, args: Vec<String>) -> Result<CliResult, String> {
    cli::kubectl(&cluster, &args).await
}

/// Caminho do binário em uso, para a barra de estado.
#[tauri::command]
fn dlx_bin() -> String {
    cli::bin().display().to_string()
}

/// Diretório HOME do utilizador, para o explorador começar aí (e o botão "ir
/// para HOME"). Lê `$HOME` sem passar pelo plugin de path; cai em "/" se faltar.
#[tauri::command]
fn dlx_home_dir() -> String {
    std::env::var("HOME").unwrap_or_else(|_| "/".to_string())
}

/// Grava TEXTO num caminho ESCOLHIDO pelo utilizador no diálogo de gravação
/// nativo. É o ÚNICO caminho de escrita da app: o plugin `fs` só tem permissões
/// de LEITURA (ver capabilities/default.json), por isso o webview não pode
/// escrever em lado nenhum por conta própria. O caminho vem sempre de uma ação
/// explícita do utilizador (save-dialog), nunca de dados não confiáveis.
#[tauri::command]
async fn dlx_save_text(path: String, content: String) -> Result<(), String> {
    tokio::fs::write(&path, content)
        .await
        .map_err(|e| format!("não foi possível gravar em {path}: {e}"))
}

/// Grava TEXTO no caminho de um ficheiro ABERTO no IDE integrado (§10). É o
/// segundo (e último) caminho de escrita da app, a par de `dlx_save_text`: o
/// plugin `fs` continua só-leitura, por isso o webview nunca escreve por conta
/// própria. A diferença de intenção é o Ctrl+S / botão Guardar — o caminho não
/// vem de um save-dialog mas do ficheiro que o utilizador abriu no explorador
/// do editor, por isso VALIDAMOS: tem de ser ABSOLUTO e não-vazio (recusa
/// caminhos relativos ou vazios, que poderiam resolver contra o cwd do engine).
/// NÃO cria diretórios nem segue intenções implícitas: grava onde foi pedido.
#[tauri::command]
async fn dlx_write_text(path: String, content: String) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("caminho vazio: nada para gravar".to_string());
    }
    if !std::path::Path::new(trimmed).is_absolute() {
        return Err(format!("caminho não é absoluto: {trimmed}"));
    }
    tokio::fs::write(trimmed, content)
        .await
        .map_err(|e| format!("não foi possível gravar em {trimmed}: {e}"))
}

/// O sistema onde isto corre, para o frontend poder ser nativo onde tem de ser.
///
/// Num Mac a janela tem semáforos (os três círculos, à ESQUERDA) e a aplicação
/// tem um menu na barra do sistema. No Windows e no Linux não tem nem um nem
/// outro, e é a app que os desenha. Sem saber onde está, o frontend desenha
/// sempre os seus — e foi isso que aconteceu: numa captura de 2026-12-03 a app
/// mostrava, num Mac, botões de janela ao estilo Windows no canto DIREITO e um
/// menu próprio em português ao lado do menu nativo em inglês que o macOS já
/// estava a mostrar. Dois menus e os botões no sítio errado.
#[tauri::command]
fn dlx_platform() -> &'static str {
    std::env::consts::OS
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // A janela, onde o sistema tem opinião sobre ela.
        //
        // A configuração passa a trazer `decorations: true` + `titleBarStyle:
        // Overlay` + `hiddenTitle: true`, e isso é para o **macOS**: devolve os
        // semáforos (os três círculos, à esquerda) e põe-nos POR CIMA do nosso
        // cabeçalho em vez de numa barra à parte — o que o VS Code e o Podman
        // Desktop fazem. O `hiddenTitle` tira o título centrado, que numa barra
        // transparente aparecia por cima do nosso conteúdo.
        //
        // **Porque é que não é em tempo de execução.** Foi a primeira tentativa
        // e está medida: `set_decorations(true)` seguido de
        // `set_title_bar_style(Overlay)` no `setup()` dá uma barra nativa CLARA
        // por cima do cabeçalho escuro — o `Overlay` não pega. O motivo está na
        // implementação: `Overlay` é `titlebar_transparent` +
        // `fullsize_content_view`, e o `set_decorations` reescreve a máscara de
        // estilo da janela por cima disso. Na criação o Tauri aplica os três
        // juntos e o resultado é o certo.
        //
        // O custo está aqui e é das OUTRAS plataformas: `decorations: true` no
        // Windows e no Linux traria uma barra nativa por cima da nossa. Por
        // isso o `setup()` volta a tirá-las lá — ao preço de um possível
        // relance da moldura no arranque. Não está medido: nenhuma das duas é
        // construída em CI (ver as issues #18 e #19), e dizê-lo é melhor do que
        // deixar alguém descobri-lo.
        .setup(|_app| {
            // O menu NATIVO (macOS). Substitui o que o Tauri cria por omissão
            // — `File · Edit · View · Window · Help`, em inglês — pelos itens
            // reais da app, e com ele o frontend deixa de desenhar o dele:
            // passa a haver UM menu, na língua da app, onde um utilizador de
            // Mac o procura. Ver src/menu.rs para o porquê de o `Editar` ser
            // feito de itens predefinidos.
            #[cfg(target_os = "macos")]
            {
                let h = _app.handle();
                match menu::build(h) {
                    Ok(m) => {
                        if let Err(e) = _app.set_menu(m) {
                            eprintln!("menu nativo: não ficou aplicado ({e})");
                        }
                    }
                    // Um menu que não se monta não pode derrubar a app: o
                    // frontend ainda desenha o dele quando não sabe a
                    // plataforma, e perder o menu é menos mau do que não
                    // arrancar. Mas DIZ-SE — um menu em falta em silêncio é um
                    // Cmd+C que deixou de funcionar sem razão aparente.
                    Err(e) => eprintln!("menu nativo: não foi montado ({e})"),
                }
                _app.on_menu_event(|app, ev| menu::on_event(app, ev.id().as_ref()));
            }
            #[cfg(not(target_os = "macos"))]
            {
                use tauri::Manager;
                if let Some(w) = _app.get_webview_window("main") {
                    let _ = w.set_decorations(false);
                }
            }
            Ok(())
        })
        // Plugins oficiais do SO (eixo A). O window-state restaura a geometria
        // da janela ao arrancar e guarda-a ao sair (§7) — tem de entrar cedo
        // para apanhar a criação da janela. Os restantes expõem comandos que o
        // frontend invoca por `lib/native.ts`, autorizados em
        // `capabilities/default.json`.
        // O estado da janela guarda GEOMETRIA, não a moldura.
        //
        // Medido a 2026-12-03, e foi o que fez os semáforos desaparecerem
        // depois de a configuração os pedir: o plugin guarda e repõe também o
        // `decorated`, e o `~/Library/Application Support/<app>/
        // .window-state.json` desta máquina tinha `"decorated": false` de todos
        // os arranques anteriores. Ou seja, repunha-o POR CIMA do que a
        // configuração pede, a cada arranque, e a janela ficava sem semáforos e
        // sem barra — sem forma de se fechar com o rato.
        //
        // A moldura é uma decisão da PLATAFORMA (ver o bloco da janela abaixo),
        // não uma preferência que o utilizador arrastou. Guardá-la é guardar a
        // decisão da versão anterior da app e impô-la à seguinte.
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::all()
                        & !tauri_plugin_window_state::StateFlags::DECORATIONS,
                )
                .build(),
        )
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        // Explorador de ficheiros (eixo A): LEITURA do filesystem. O scope
        // amplo (read-only) vive em capabilities/default.json; a escrita NÃO
        // passa por aqui (ver `dlx_save_text`).
        .plugin(tauri_plugin_fs::init())
        .manage(docker::Bridge::default())
        .manage(forward::Forwards::default())
        .manage(stream::Streams::default())
        .manage(stream::NodeLogs::default())
        .manage(stream::NodeEvents::default())
        .manage(stream::NodeExecs::default())
        .manage(exec::Execs::default())
        .invoke_handler(tauri::generate_handler![
            dlx_platform,
            dlx_forward_sync,
            dlx_docker_bridge,
            dlx_docker_state,
            dlx_machine_status,
            dlx_json,
            dlx_run,
            dlx_login,
            dlx_risk,
            dlx_kubectl,
            dlx_bin,
            dlx_home_dir,
            dlx_save_text,
            dlx_write_text,
            stream::dlx_stream_start,
            stream::dlx_stream_stop,
            stream::node_logs_start,
            stream::node_logs_stop,
            stream::node_exec_start,
            stream::node_exec_write,
            stream::node_exec_resize,
            stream::node_exec_stop,
            stream::node_events_start,
            stream::node_events_stop,
            exec::dlx_exec_start,
            exec::dlx_exec_write,
            exec::dlx_exec_resize,
            exec::dlx_exec_stop,
            exec::dlx_host_identity,
            node::node_vm_list,
            node::node_vm_get,
            node::node_vm_create,
            node::node_vm_start,
            node::node_vm_stop,
            node::node_vm_delete,
            node::node_vm_snapshot_create,
            node::node_vm_snapshots,
            node::node_vm_snapshot_restore,
            node::node_containers,
            node::node_container,
            node::node_container_create,
            node::node_container_start,
            node::node_container_stop,
            node::node_container_restart,
            node::node_container_delete,
            node::node_container_stats,
            node::node_networks,
            node::node_network,
            node::node_network_create,
            node::node_network_delete,
            node::node_network_connect,
            node::node_network_disconnect,
            node::node_volumes,
            node::node_volume_create,
            node::node_volume_delete,
            node::node_images,
            node::node_image_pull,
            node::node_image_delete,
            node::node_pods,
            node::node_pod_create,
            node::node_pod_delete,
            node::node_stack_plan,
            node::node_stack_apply,
            node::node_stack_destroy
        ])
        .run(tauri::generate_context!())
        .expect("erro ao iniciar o Delonix Desktop");
}
