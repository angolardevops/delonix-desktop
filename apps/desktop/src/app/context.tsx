import { createContext, useContext } from "react";
import type { DelonixClient } from "../lib/client";
import type { EngineInfo } from "../lib/engine";
import type { Argv } from "../lib/cli";
import type { RiskLevel } from "../lib/types";

export type Route =
  | { name: "overview" }
  | { name: "workspaces" }
  | { name: "workloads" }
  | { name: "workload"; id: string }
  | { name: "create" }
  | { name: "images" }
  | { name: "build" }
  | { name: "volumes" }
  | { name: "secrets" }
  | { name: "backups" }
  | { name: "declarative" }
  | { name: "studio" }
  | { name: "kubernetes" }
  | { name: "networks" }
  | { name: "registries" }
  | { name: "events" }
  | { name: "logs" }
  | { name: "files" }
  | { name: "ide"; path?: string }
  | { name: "capabilities" }
  | { name: "extensions" }
  | { name: "settings"; section?: "general" | "resources" | "ai" };

/// Os nomes das rotas, em dados — porque o `Route` é um tipo e um tipo não
/// existe em tempo de execução, e o teste da navegação precisa de os percorrer.
///
/// As duas verificações abaixo são do COMPILADOR: esta lista tem de ser
/// exactamente a união `Route["name"]`, nem a mais nem a menos. Sem elas, uma
/// rota nova entrava no `Route` e não entrava aqui, e o teste que exige que
/// toda a rota esteja na navegação passava por não a conhecer — um portão que
/// não vê o que devia barrar.
export const ROUTE_NAMES = [
  "overview", "workspaces", "workloads", "workload", "create", "images", "build",
  "volumes", "secrets", "backups", "declarative", "studio", "kubernetes", "networks",
  "registries", "events", "logs", "files", "ide", "capabilities", "extensions", "settings",
] as const;

type SemFaltar = Exclude<Route["name"], (typeof ROUTE_NAMES)[number]> extends never ? true : never;
type SemSobrar = Exclude<(typeof ROUTE_NAMES)[number], Route["name"]> extends never ? true : never;
const _todasListadas: SemFaltar = true;
const _nenhumaInventada: SemSobrar = true;
void _todasListadas;
void _nenhumaInventada;

export type DockTab = "terminal" | "logs" | "assistant" | "activity";

export interface AppCtx {
  client: DelonixClient;
  // Versão/capacidades do engine, descobertas UMA vez ao arrancar (§3). `null`
  // enquanto a 1.ª leitura não chega. A StatusBar/ContextPicker mostram-na e
  // sinalizam uma versão fora da família testada (sem esconder features).
  engine: EngineInfo | null;
  route: Route;
  go: (r: Route) => void;
  openDock: (tab: DockTab) => void;
  openPalette: () => void;
  // Executa uma ação do CLI: pede confirmação se o risco o exige, regista no
  // histórico e mostra o resultado. Devolve true se correu bem.
  act: (argv: Argv, label: string) => Promise<boolean>;
  // Como `act`, mas corre uma operação ARBITRÁRIA (ex.: node.v1) em vez de um
  // argv do CLI: pede confirmação segundo `risk`, regista no histórico e mostra
  // o resultado. A `fn` lança em caso de falha. Devolve true se correu bem.
  actRun: (label: string, risk: RiskLevel, fn: () => Promise<unknown>) => Promise<boolean>;
  history: HistoryEntry[];
  // Navegação colapsável (hamburger). Estado persistido em localStorage.
  sidebarCollapsed: boolean;
  toggleSidebar: () => void;
  // Namespace de isolamento ATIVA (seletor global na TitleBar). Persistida em
  // localStorage. As listas escopadas (`workload ls -n`, `volume ls -n`) e as
  // suas chaves no resourceStore incluem-na, por isso mudar recarrega as telas.
  namespace: string;
  setNamespace: (ns: string) => void;
  // Mensagem efémera no canto (reutilizada pelo menu da TitleBar, p.ex. para
  // confirmar "Link copiado"). `ok` controla a cor da barra lateral do toast.
  toast: (text: string, ok?: boolean) => void;
}

export interface HistoryEntry {
  at: Date;
  label: string;
  command: string;
  ok: boolean;
}

export const Ctx = createContext<AppCtx | null>(null);

export const useApp = () => {
  const c = useContext(Ctx);
  if (!c) throw new Error("useApp fora do <Ctx.Provider>");
  return c;
};
