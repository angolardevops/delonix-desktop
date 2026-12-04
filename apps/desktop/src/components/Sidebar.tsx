// O CARRIL: as áreas, e só elas.
//
// Tinha 20 destinos em três grupos. Passa a ter as áreas de `lib/nav.ts`, com
// as secções na segunda coluna (`SubNav`) — ver o porquê escrito lá. O que
// ESTE ficheiro deixou de fazer é decidir o que existe: a árvore é dados, e um
// teste exige que nenhuma rota fique sem lugar nela.

import { useApp } from "../app/context";
import { useResource } from "../lib/hooks";
import { NAV, type NavCount, areaOf } from "../lib/nav";
import { Icon } from "./Icon";

export function Sidebar() {
  const { client, route, go, openDock, sidebarCollapsed } = useApp();
  const dash = useResource("dashboard", () => client.dash(), 10000).data;
  const providers = useResource("providers", () => client.providers(), 60000).data;
  const unsupported = providers
    ?.flatMap((p) => p.capabilities)
    .filter((c) => c.state !== "supported" && c.state !== "partial").length;

  const counts: Record<NavCount, number | undefined> = {
    workloads: dash ? dash.containers_total + dash.vms_total : undefined,
    images: dash?.images_total,
    volumes: dash?.volumes_total,
    secrets: dash?.secrets_total,
    networks: dash?.networks_total,
  };
  const activeArea = areaOf(route.name);

  return (
    <nav id="sidebar-nav" className={`sidebar${sidebarCollapsed ? " rail" : ""}`} aria-label="Navegação principal">
      <ul>
        {NAV.map((a) => {
          // Uma área com secções abre na primeira delas; uma área que é um
          // destino abre nele. O clique nunca leva a lado nenhum.
          const target = a.route ?? a.children?.[0].route;
          const on = a.id === activeArea;
          // O contador do carril é só o da área que É um destino — numa área
          // com secções, o número pertence à secção e aparece na 2.ª coluna.
          const count = a.route ? counts[a.id as NavCount] : undefined;
          // O emblema sobe ao carril mesmo quando o problema vive numa secção:
          // esconder o número atrás de um clique é esconder o que ele serve.
          const badge = a.children?.some((c) => c.badge === "unsupported") ? unsupported : undefined;
          return (
            <li key={a.id}>
              <button
                type="button"
                className={`nav${on ? " on" : ""}`}
                aria-current={on ? "page" : undefined}
                title={sidebarCollapsed ? a.label : undefined}
                aria-label={sidebarCollapsed ? a.label : undefined}
                onClick={() => target && go(target)}
              >
                <Icon name={a.icon} size={20} />
                <span className="nav-label">{a.label}</span>
                {count !== undefined && <span className="count">{count}</span>}
                {!!badge && <span className="chip bad nav-badge" aria-label={`${badge} por resolver`}>{badge}</span>}
              </button>
            </li>
          );
        })}
        <li>
          <button
            type="button"
            className="nav"
            title={sidebarCollapsed ? "Assistente" : undefined}
            aria-label={sidebarCollapsed ? "Assistente" : undefined}
            onClick={() => openDock("assistant")}
          >
            <Icon name="assistant" />
            <span className="nav-label">Assistente</span>
          </button>
        </li>
      </ul>
      <div className="sidebar-foot">
        <div className="foot-line" style={{ color: client.live ? "var(--ok)" : "var(--warn)" }} title={client.live ? "Engine ligado" : "Duplo local (sem Tauri)"}>
          <span className="dot" />
          <span className="foot-text">{client.live ? "Engine ligado" : "Duplo local (sem Tauri)"}</span>
        </div>
        <div className="muted foot-text" style={{ fontSize: 12 }}>rootless · cgroup v2</div>
      </div>
    </nav>
  );
}
