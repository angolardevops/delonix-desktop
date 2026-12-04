// O outro lado do menu nativo do macOS (ver `src-tauri/src/menu.rs`).
//
// O Rust monta o menu na barra do sistema e, quando alguém escolhe um item,
// emite `dlx-menu` com o ID do item. Aqui estão os tratadores desses ids.
//
// **Porque é que isto é um mapa e não um `switch` dentro do componente.** Os
// ids são escritos duas vezes — uma em Rust, outra aqui — e nada na linguagem
// obriga as duas listas a concordar: um item novo no menu nativo que ninguém
// trate deste lado é um item que não faz NADA, sem erro nem aviso. O teste ao
// lado (`menu.test.ts`) lê o ficheiro Rust, extrai os ids e exige um tratador
// para cada. Só é verificável porque as chaves estão num sítio que se pode ler.

import type { Route } from "../app/context";

/// O nome do evento. Tem de ser igual ao `MENU_EVENT` do Rust.
export const MENU_EVENT = "dlx-menu";

export interface MenuContext {
  go: (r: Route) => void;
  openDock: (tab: "terminal" | "logs" | "assistant" | "activity") => void;
  openPalette: () => void;
  about: () => void;
  copyDocs: () => void;
  reload: () => void;
}

/// Um tratador por id. As chaves deste objecto SÃO o contrato com o Rust.
export function menuHandlers(c: MenuContext): Record<string, () => void> {
  return {
    "new-workload": () => c.go({ name: "create" }),
    settings: () => c.go({ name: "settings" }),
    palette: c.openPalette,
    overview: () => c.go({ name: "overview" }),
    events: () => c.go({ name: "events" }),
    capabilities: () => c.go({ name: "capabilities" }),
    "dock-terminal": () => c.openDock("terminal"),
    "dock-logs": () => c.openDock("logs"),
    reload: c.reload,
    workloads: () => c.go({ name: "workloads" }),
    images: () => c.go({ name: "images" }),
    build: () => c.go({ name: "build" }),
    volumes: () => c.go({ name: "volumes" }),
    networks: () => c.go({ name: "networks" }),
    "copy-docs": c.copyDocs,
  };
}
