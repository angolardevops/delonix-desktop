//! O menu NATIVO do macOS.
//!
//! **Porquê.** Numa captura de 2026-12-03 a app mostrava, num Mac, DOIS menus:
//! o que o Tauri cria por omissão na barra do sistema (`File · Edit · View ·
//! Window · Help`, em inglês) e o que a app desenha dentro da janela
//! (`Ficheiro · Editar · Ver · Workloads · Janela · Ajuda`, em português). O
//! comentário que justificava o segundo dizia «com `decorations:false` não há
//! menu nativo do SO» — num Mac há, e sempre houve.
//!
//! Este módulo substitui o menu por omissão pelos itens REAIS da app, e o
//! frontend deixa de desenhar o dele num Mac (ver `components/TitleBar.tsx`).
//! Fica um menu, na língua da app, no sítio onde um utilizador de Mac o procura.
//!
//! **O `Editar` não é cosmético.** Num WKWebView, o `Cmd+C`, o `Cmd+V` e o
//! `Cmd+A` dentro de uma caixa de texto vêm dos equivalentes de teclado dos
//! itens NATIVOS de Editar. Um menu sem eles deixa a app sem copiar e colar —
//! por isso são itens predefinidos do próprio Tauri e não comandos nossos.
//!
//! **Só macOS.** No Windows e no Linux o menu da janela fica como está: lá a
//! app desenha o seu cabeçalho e não há barra de sistema onde pôr isto.

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, Runtime};

/// O evento que leva ao frontend o item escolhido. O payload é o id do item.
pub const MENU_EVENT: &str = "dlx-menu";

/// Os ids dos itens que a app trata. Cada um é uma constante PORQUE o
/// frontend tem de ter um tratador para cada: o teste
/// `apps/desktop/src/lib/menu.test.ts` lê ESTE ficheiro, extrai as constantes
/// abaixo e exige que nenhuma fique sem tratador do outro lado. Um id escrito
/// à mão nos dois sítios é como os dois deixam de concordar em silêncio — e o
/// silêncio aqui é um item de menu que não faz nada.
pub const NEW_WORKLOAD: &str = "new-workload";
pub const SETTINGS: &str = "settings";
pub const PALETTE: &str = "palette";
pub const OVERVIEW: &str = "overview";
pub const EVENTS: &str = "events";
pub const CAPABILITIES: &str = "capabilities";
pub const DOCK_TERMINAL: &str = "dock-terminal";
pub const DOCK_LOGS: &str = "dock-logs";
pub const RELOAD: &str = "reload";
pub const WORKLOADS: &str = "workloads";
pub const IMAGES: &str = "images";
pub const BUILD: &str = "build";
pub const VOLUMES: &str = "volumes";
pub const NETWORKS: &str = "networks";
pub const COPY_DOCS: &str = "copy-docs";

fn item<R: Runtime>(
    app: &AppHandle<R>,
    id: &str,
    text: &str,
    accel: Option<&str>,
) -> tauri::Result<MenuItem<R>> {
    MenuItem::with_id(app, id, text, true, accel)
}

/// Monta o menu da aplicação. Os itens que o sistema já sabe fazer melhor do
/// que nós (copiar, minimizar, sair, ecrã inteiro) são os PREDEFINIDOS do
/// Tauri: trazem o equivalente de teclado e o comportamento certos de borla.
pub fn build<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let sep = || PredefinedMenuItem::separator(app);

    // O primeiro submenu é SEMPRE o da aplicação no macOS — é dele que saem o
    // «Sobre», o «Ocultar» e o «Sair» (Cmd+Q). Sem ele a app fica sem Cmd+Q.
    let app_menu = Submenu::with_items(
        app,
        "Delonix Desktop",
        true,
        &[
            &PredefinedMenuItem::about(app, Some("Sobre o Delonix Desktop"), None)?,
            &sep()?,
            &item(app, SETTINGS, "Definições…", Some("CmdOrCtrl+,"))?,
            &sep()?,
            &PredefinedMenuItem::services(app, Some("Serviços"))?,
            &sep()?,
            &PredefinedMenuItem::hide(app, Some("Ocultar o Delonix Desktop"))?,
            &PredefinedMenuItem::hide_others(app, Some("Ocultar os outros"))?,
            &PredefinedMenuItem::show_all(app, Some("Mostrar tudo"))?,
            &sep()?,
            &PredefinedMenuItem::quit(app, Some("Sair do Delonix Desktop"))?,
        ],
    )?;

    let ficheiro = Submenu::with_items(
        app,
        "Ficheiro",
        true,
        &[
            &item(app, NEW_WORKLOAD, "Novo workload", Some("CmdOrCtrl+N"))?,
            &sep()?,
            &PredefinedMenuItem::close_window(app, Some("Fechar janela"))?,
        ],
    )?;

    // Os seis primeiros são o que faz o Cmd+C funcionar numa caixa de texto.
    let editar = Submenu::with_items(
        app,
        "Editar",
        true,
        &[
            &PredefinedMenuItem::undo(app, Some("Desfazer"))?,
            &PredefinedMenuItem::redo(app, Some("Refazer"))?,
            &sep()?,
            &PredefinedMenuItem::cut(app, Some("Cortar"))?,
            &PredefinedMenuItem::copy(app, Some("Copiar"))?,
            &PredefinedMenuItem::paste(app, Some("Colar"))?,
            &PredefinedMenuItem::select_all(app, Some("Selecionar tudo"))?,
            &sep()?,
            &item(app, PALETTE, "Pesquisar…", Some("CmdOrCtrl+K"))?,
        ],
    )?;

    let ver = Submenu::with_items(
        app,
        "Ver",
        true,
        &[
            &item(app, OVERVIEW, "Visão geral", None::<&str>)?,
            &item(app, EVENTS, "Eventos e métricas", None::<&str>)?,
            &item(app, CAPABILITIES, "Capacidades", None::<&str>)?,
            &sep()?,
            &item(app, DOCK_TERMINAL, "Terminal", None::<&str>)?,
            &item(app, DOCK_LOGS, "Logs", None::<&str>)?,
            &sep()?,
            &item(app, RELOAD, "Recarregar", Some("CmdOrCtrl+R"))?,
        ],
    )?;

    let workloads = Submenu::with_items(
        app,
        "Workloads",
        true,
        &[
            &item(app, WORKLOADS, "Todos os workloads", None::<&str>)?,
            &item(app, NEW_WORKLOAD, "Novo…", None::<&str>)?,
            &sep()?,
            &item(app, IMAGES, "Imagens", None::<&str>)?,
            &item(app, BUILD, "Construir imagem", None::<&str>)?,
            &item(app, VOLUMES, "Volumes", None::<&str>)?,
            &item(app, NETWORKS, "Redes", None::<&str>)?,
        ],
    )?;

    let janela = Submenu::with_items(
        app,
        "Janela",
        true,
        &[
            &PredefinedMenuItem::minimize(app, Some("Minimizar"))?,
            &PredefinedMenuItem::maximize(app, Some("Zoom"))?,
            &PredefinedMenuItem::fullscreen(app, Some("Ecrã inteiro"))?,
            &sep()?,
            &PredefinedMenuItem::bring_all_to_front(app, Some("Trazer tudo para a frente"))?,
        ],
    )?;

    let ajuda = Submenu::with_items(
        app,
        "Ajuda",
        true,
        &[&item(
            app,
            COPY_DOCS,
            "Copiar link da documentação",
            None::<&str>,
        )?],
    )?;

    Menu::with_items(
        app,
        &[
            &app_menu, &ficheiro, &editar, &ver, &workloads, &janela, &ajuda,
        ],
    )
}

/// Leva o item escolhido ao frontend, que é quem sabe navegar e abrir docas.
/// Um id que o frontend não conheça não faz nada — e o teste de `IDS` ao lado
/// existe para que isso não aconteça em silêncio.
pub fn on_event<R: Runtime>(app: &AppHandle<R>, id: &str) {
    let _ = app.emit(MENU_EVENT, id);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A lista existe só para o teste: em produção quem usa cada constante é o
    /// `build()`, e é por isso que elas não são código morto.
    const TODAS: &[&str] = &[
        NEW_WORKLOAD,
        SETTINGS,
        PALETTE,
        OVERVIEW,
        EVENTS,
        CAPABILITIES,
        DOCK_TERMINAL,
        DOCK_LOGS,
        RELOAD,
        WORKLOADS,
        IMAGES,
        BUILD,
        VOLUMES,
        NETWORKS,
        COPY_DOCS,
    ];

    // Um id repetido faria o frontend tratar duas entradas como uma; um id
    // vazio não chegaria lá de forma nenhuma.
    #[test]
    fn os_ids_sao_unicos_e_nao_vazios() {
        let mut vistos = std::collections::HashSet::new();
        for id in TODAS {
            assert!(!id.is_empty(), "id vazio na lista");
            assert!(vistos.insert(*id), "id repetido: {id}");
        }
    }

    // O `new-workload` aparece em DOIS submenus de propósito (Ficheiro e
    // Workloads), como no menu que isto substitui — e com o mesmo id, para que
    // o frontend não tenha de saber de onde veio.
    #[test]
    fn criar_workload_tem_um_id_so_apesar_de_aparecer_duas_vezes() {
        assert_eq!(TODAS.iter().filter(|i| **i == NEW_WORKLOAD).count(), 1);
    }
}
