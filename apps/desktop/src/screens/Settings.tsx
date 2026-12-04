import { useEffect, useState } from "react";
import { useApp } from "../app/context";
import { Chip, CliHint, PageHead, Planned } from "../components/ui";
import { cmd } from "../lib/cli";
import type { DockerBridgeState } from "../lib/types";

type Section = "general" | "resources" | "ai";

export function Settings({ section = "general" }: { section?: Section }) {
  const [s, setS] = useState<Section>(section);
  useEffect(() => setS(section), [section]);
  const items: { id: Section; label: string }[] = [
    { id: "general", label: "Geral" },
    { id: "resources", label: "Recursos" },
    { id: "ai", label: "IA e MCP" },
  ];
  return (
    <div style={{ display: "flex", flex: 1, minHeight: 0 }}>
      <aside style={{ width: 220, flex: "none", borderRight: "1px solid var(--line)", background: "var(--panel)", padding: "16px 0" }}>
        <div style={{ padding: "0 16px 10px", fontSize: 18, fontWeight: 600 }}>Definições</div>
        {items.map((i) => (
          <button key={i.id} type="button" className={`nav${s === i.id ? " on" : ""}`} style={s === i.id ? { background: "var(--side)" } : undefined} onClick={() => setS(i.id)}>
            {i.label}
          </button>
        ))}
      </aside>
      <div style={{ flex: 1, overflow: "auto" }}>
        {s === "general" && <General />}
        {s === "resources" && <Resources />}
        {s === "ai" && <AiMcp />}
      </div>
    </div>
  );
}

function General() {
  const { client } = useApp();
  const [bin, setBin] = useState("");
  useEffect(() => void client.binary().then(setBin), [client]);
  return (
    <>
      <PageHead title="Geral" />
      <div className="section" style={{ padding: "14px 32px" }}>
        <dl className="kv" style={{ gridTemplateColumns: "180px 1fr" }}>
          <dt>Binário do CLI</dt><dd className="mono">{bin}</dd>
          <dt>Fonte dos dados</dt><dd>{client.live ? <Chip tone="ok">runtime vivo</Chip> : <Chip tone="warn">duplo local</Chip>}</dd>
          <dt>Variável</dt><dd className="mono">DELONIX_BIN · DELONIX_ROOT</dd>
        </dl>
      </div>
      <SocketDocker />
    </>
  );
}

// O socket Docker deste Mac. Opt-in: um socket Docker é controlo TOTAL do
// motor — quem o lê cria, corre e remove workloads. Nasce 0600, como o do
// Docker Desktop, mas ligá-lo sem ninguém pedir não é decisão da app.
function SocketDocker() {
  const { client, toast } = useApp();
  const [st, setSt] = useState<DockerBridgeState>({ on: false, docker_host: null, problem: null });
  const [busy, setBusy] = useState(false);
  useEffect(() => { void client.dockerState().then(setSt).catch(() => {}); }, [client]);

  const alternar = async () => {
    setBusy(true);
    try {
      const r = await client.dockerBridge(!st.on);
      setSt(r);
      if (r.problem) toast(r.problem, false);
      else toast(r.on ? "Socket Docker ligado" : "Socket Docker desligado", true);
    } catch (e) {
      setSt({ on: false, docker_host: null, problem: String(e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="section" style={{ padding: "14px 32px" }}>
      <h2>Socket Docker deste Mac</h2>
      <p style={{ margin: "0 0 8px", color: "var(--tx2)" }}>
        Põe a fatia da Docker Engine API que o motor serve num socket unix aqui, para o
        <span className="mono"> docker</span>, o <span className="mono">compose</span> e os
        Testcontainers que já tem continuarem a funcionar. São <strong>21 rotas</strong>; as
        outras <strong>7</strong> respondem 404 <em>pelo nome</em>, nunca um sucesso calado.
      </p>
      <div style={{ display: "flex", alignItems: "center", gap: 10, marginBottom: 8 }}>
        <button className={st.on ? "btn" : "btn pri"} type="button" disabled={busy} onClick={() => void alternar()}>
          {busy ? "…" : st.on ? "Desligar" : "Ligar"}
        </button>
        {st.on ? <Chip tone="ok" dot>a atender</Chip> : <Chip tone="neu">desligado</Chip>}
        <span className="muted" style={{ fontSize: 12 }}>fica ligado enquanto a app estiver aberta — não persiste</span>
      </div>
      {st.docker_host && <pre className="code">export DOCKER_HOST={st.docker_host}</pre>}
      {st.on && (
        <p className="muted" style={{ margin: "0 0 8px", fontSize: 12 }}>
          Desligar fecha o socket DESTE Mac. O <span className="mono">serve docker-api</span> fica
          de pé no convidado, onde só é alcançável de dentro — por isso voltar a ligar é imediato.
        </p>
      )}
      {st.problem && (
        <p className="mono" style={{ margin: 0, fontSize: 12, color: "var(--bad)" }}>{st.problem}</p>
      )}
      <CliHint argv={["serve", "docker-api", "--matrix"]} compact />
    </div>
  );
}

function Resources() {
  return (
    <>
      <PageHead title="Recursos" subtitle="Limites dependem da delegação de cgroups no host" />
      <div className="section" style={{ padding: "14px 32px" }}>
        <p style={{ margin: 0, color: "var(--tx2)" }}>
          Sem delegação de cgroups, <span className="mono">--memory</span>/<span className="mono">--cpus</span> são aceites e não têm efeito. O engine diagnostica e corrige com <span className="mono">delonix system setup --delegate</span> (privilegiado: a app mostra o comando, não o executa).
        </p>
        <CliHint argv={cmd.doctor()} compact />
      </div>
    </>
  );
}

function AiMcp() {
  return (
    <>
      <PageHead title="IA e MCP" subtitle="Modelos, para onde os dados podem ir, e o que o assistente pode fazer" />
      <div className="section" style={{ padding: "14px 32px" }}>
        <h2>Servidor MCP do Delonix</h2>
        <p style={{ margin: 0, color: "var(--tx2)" }}>Já existe no engine: transporte stdio, ferramentas com nível de risco e auditoria. Para ligar um cliente externo:</p>
        <pre className="code">claude mcp add delonix -- delonix mcp serve</pre>
        <CliHint argv={cmd.mcpTools()} compact />
      </div>
      <Planned what="Fornecedores de modelo (Ollama, Claude, OpenAI, Gemini, compatível OpenAI) e políticas por namespace" dependsOn="o anfitrião MCP da app (PROMPT.md §9)" />
      <div className="table-wrap" style={{ marginTop: 14 }}>
        <table>
          <thead><tr><th>Nível de risco (engine)</th><th>Exemplos</th><th>Comportamento na app</th></tr></thead>
          <tbody>
            <tr><td><Chip tone="ok">READ</Chip></td><td className="mono">resource.list · logs.query · metrics.query</td><td>Permitido</td></tr>
            <tr><td><Chip tone="ok">SAFE_WRITE</Chip></td><td className="mono">task.cancel</td><td>Permitido</td></tr>
            <tr><td><Chip tone="warn">DISRUPTIVE</Chip></td><td className="mono">container.restart</td><td>Pede aprovação</td></tr>
            <tr><td><Chip tone="bad">DESTRUCTIVE</Chip></td><td className="mono">—</td><td>Bloqueado por omissão</td></tr>
            <tr><td><Chip tone="bad">PRIVILEGED</Chip></td><td className="mono">qualquer ferramenta desconhecida</td><td>Bloqueado</td></tr>
          </tbody>
        </table>
      </div>
    </>
  );
}
