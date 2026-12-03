// A árvore de navegação, em DADOS e num sítio só.
//
// **Porquê.** A barra lateral tinha 20 itens num único nível, em três grupos
// (`Trabalho`, `Operar`, `Sistema`). Vinte destinos lado a lado não é uma
// hierarquia: é uma lista, e quem chega não distingue o que usa todos os dias
// do que abre uma vez por mês. As ferramentas desta família resolvem-no com
// DOIS níveis — um carril curto de áreas e uma segunda coluna com as secções
// da área activa (o Podman Desktop põe onze sub-secções do Kubernetes nessa
// coluna). Aqui são 20 destinos em 9 áreas.
//
// **E vive aqui, em dados, por uma razão que este repositório já pagou noutro
// sítio.** Uma árvore escrita dentro do componente é uma lista que nada obriga
// a concordar com as rotas que a app sabe servir: uma rota nova entra no
// `switch` do App.tsx, não entra na navegação, e passa a existir sem ninguém
// lhe chegar. Com a árvore em dados, o teste ao lado exige que TODA a rota
// esteja aqui ou esteja na lista de exclusões — que obriga a decidir, em vez
// de esquecer.

import type { Route } from "../app/context";

/// Contadores que o painel já traz; a barra só os nomeia.
export type NavCount = "workloads" | "images" | "volumes" | "secrets" | "networks";

export interface NavLeaf {
  route: Route;
  label: string;
  count?: NavCount;
  /// O único emblema: capacidades que o anfitrião não serve.
  badge?: "unsupported";
}

export interface NavArea {
  id: string;
  icon: string;
  label: string;
  /// Para onde vai o clique no carril. Com filhos, é o primeiro deles.
  children?: NavLeaf[];
  /// Sem filhos, a área É um destino.
  route?: Route;
}

export const NAV: NavArea[] = [
  { id: "overview", icon: "overview", label: "Visão geral", route: { name: "overview" } },

  { id: "workloads", icon: "workloads", label: "Workloads", route: { name: "workloads" } },

  // Tudo o que produz ou guarda um artefacto OCI. O `registries` está aqui e
  // não em Sistema porque o que se faz com ele é puxar e empurrar imagens.
  { id: "images", icon: "images", label: "Imagens", children: [
    { route: { name: "images" }, label: "Imagens", count: "images" },
    { route: { name: "build" }, label: "Construir" },
    { route: { name: "registries" }, label: "Registries" },
  ] },

  // «Dados» e não «Armazenamento»: um segredo não é armazenamento, mas é — como
  // o volume e o backup — estado que o workload monta, produz ou recupera. Os
  // três respondem à mesma pergunta («o que é que isto guarda?»), e separar o
  // segredo num nível próprio por pureza taxonómica devolvia um item ao carril.
  { id: "data", icon: "volumes", label: "Dados", children: [
    { route: { name: "volumes" }, label: "Volumes", count: "volumes" },
    { route: { name: "secrets" }, label: "Segredos", count: "secrets" },
    { route: { name: "backups" }, label: "Backups" },
  ] },

  { id: "networks", icon: "networks", label: "Rede", route: { name: "networks" } },

  { id: "kubernetes", icon: "kubernetes", label: "Kubernetes", route: { name: "kubernetes" } },

  // O que DESCREVE a infraestrutura, por oposição ao que a corre.
  { id: "declarative", icon: "declarative", label: "Declarativo", children: [
    { route: { name: "declarative" }, label: "Manifestos" },
    { route: { name: "studio" }, label: "Architecture Studio" },
    { route: { name: "workspaces" }, label: "Workspaces" },
  ] },

  // O que se olha quando algo corre mal. O Editor está aqui porque é para onde
  // se vai a seguir ao log — abrir o ficheiro que o explica.
  { id: "observe", icon: "events", label: "Observar", children: [
    { route: { name: "events" }, label: "Eventos e métricas" },
    { route: { name: "logs" }, label: "Logs" },
    { route: { name: "files" }, label: "Ficheiros" },
    { route: { name: "ide" }, label: "Editor" },
  ] },

  { id: "system", icon: "settings", label: "Sistema", children: [
    { route: { name: "capabilities" }, label: "Capacidades", badge: "unsupported" },
    { route: { name: "extensions" }, label: "Extensões" },
    { route: { name: "settings" }, label: "Definições" },
  ] },
];

/// As rotas que NÃO estão na navegação, e porquê. Uma rota nova tem de entrar
/// na árvore ou aqui: é esta lista que transforma «esqueci-me» em «decidi».
export const NOT_IN_NAV: Record<string, string> = {
  // Chega-se-lhe clicando numa linha da tabela de workloads. Um item de
  // navegação para «um workload» precisaria de saber qual.
  workload: "detalhe de um workload — abre-se a partir da linha dele",
  // É uma AÇÃO da área de workloads (o botão no topo do ecrã), não um destino.
  create: "ação do ecrã de workloads, não um destino",
};

/// Onde é que esta rota vive. `undefined` para as que não estão na árvore.
export function areaOf(name: Route["name"]): string | undefined {
  for (const a of NAV) {
    if (a.route?.name === name) return a.id;
    if (a.children?.some((c) => c.route.name === name)) return a.id;
  }
  // As rotas-filhas de uma área herdam-na: estando no detalhe de um workload,
  // o carril continua a marcar «Workloads». Sem isto, abrir um detalhe apagava
  // a marca da área e a segunda coluna desaparecia por baixo do utilizador.
  if (name === "workload" || name === "create") return "workloads";
  return undefined;
}

/// Toda a rota nomeada na árvore, uma vez cada.
export function routesInNav(): string[] {
  const out: string[] = [];
  for (const a of NAV) {
    if (a.route) out.push(a.route.name);
    for (const c of a.children ?? []) out.push(c.route.name);
  }
  return out;
}

/// A área activa, e as suas secções (vazio quando a área não tem segunda coluna).
export function sectionsOf(name: Route["name"]): NavLeaf[] {
  const id = areaOf(name);
  return NAV.find((a) => a.id === id)?.children ?? [];
}
