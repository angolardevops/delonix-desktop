// A SEGUNDA coluna: as secções da área activa.
//
// Existe para o carril poder ser curto. Sem ela, as 20 secções desta app
// estariam todas no primeiro nível — que foi o que esteve até aqui, e é o que
// torna uma lista de destinos indistinguível de uma hierarquia.
//
// **Não se desenha quando não há nada para desenhar.** Uma área sem secções
// (`Visão geral`, `Rede`, `Kubernetes`) não ganha uma coluna vazia a ocupar
// largura: a coluna aparece com a área que a tem e desaparece com ela.

import { useApp } from "../app/context";
import { useResource } from "../lib/hooks";
import { type NavCount, sectionsOf } from "../lib/nav";

export function SubNav() {
  const { client, route, go } = useApp();
  const sections = sectionsOf(route.name);
  const dash = useResource("dashboard", () => client.dash(), 10000).data;
  const providers = useResource("providers", () => client.providers(), 60000).data;

  // Hooks antes do retorno curto: a ordem deles não pode depender da rota.
  if (sections.length === 0) return null;

  const counts: Record<NavCount, number | undefined> = {
    workloads: dash ? dash.containers_total + dash.vms_total : undefined,
    images: dash?.images_total,
    volumes: dash?.volumes_total,
    secrets: dash?.secrets_total,
    networks: dash?.networks_total,
  };
  const unsupported = providers
    ?.flatMap((p) => p.capabilities)
    .filter((c) => c.state !== "supported" && c.state !== "partial").length;

  return (
    <nav className="subnav" aria-label="Secções desta área">
      <ul>
        {sections.map((s) => {
          const on = s.route.name === route.name;
          const count = s.count ? counts[s.count] : undefined;
          return (
            <li key={s.route.name}>
              <button
                type="button"
                className={`subnav-item${on ? " on" : ""}`}
                aria-current={on ? "page" : undefined}
                onClick={() => go(s.route)}
              >
                <span className="subnav-label">{s.label}</span>
                {count !== undefined && <span className="count">{count}</span>}
                {s.badge === "unsupported" && !!unsupported && (
                  <span className="chip bad nav-badge" aria-label={`${unsupported} por resolver`}>{unsupported}</span>
                )}
              </button>
            </li>
          );
        })}
      </ul>
    </nav>
  );
}
