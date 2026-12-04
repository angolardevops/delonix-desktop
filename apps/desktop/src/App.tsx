import { lazy, Suspense, useCallback, useEffect, useMemo, useState } from "react";
import { Ctx, type AppCtx, type DockTab, type HistoryEntry, type Route } from "./app/context";
import { BottomDock } from "./components/BottomDock";
import { CommandPalette } from "./components/CommandPalette";
import { ConfirmDialog } from "./components/ConfirmDialog";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { Sidebar } from "./components/Sidebar";
import { SubNav } from "./components/SubNav";
import { StatusBar } from "./components/StatusBar";
import { TitleBar } from "./components/TitleBar";
import { isTauri, type DelonixClient } from "./lib/client";
import { show, type Argv } from "./lib/cli";
import { describeCliError } from "./lib/errors";
import { useResource } from "./lib/hooks";
import { MockClient } from "./lib/mockClient";
import { notify } from "./lib/native";
import { TauriClient } from "./lib/tauriClient";
import type { EngineEvent, RiskLevel } from "./lib/types";

// Code-splitting por rota (eixo D): cada tela entra no seu próprio chunk,
// carregado só quando se navega para ela. O bundle inicial deixa de levar as 15
// telas de uma vez. As telas são named exports, por isso mapeamos para `default`
// (o que o React.lazy exige). Platform agrupa 4 telas num só chunk partilhado.
const Overview = lazy(() => import("./screens/Overview").then((m) => ({ default: m.Overview })));
const Workloads = lazy(() => import("./screens/Workloads").then((m) => ({ default: m.Workloads })));
const WorkloadDetail = lazy(() => import("./screens/WorkloadDetail").then((m) => ({ default: m.WorkloadDetail })));
const CreateWorkload = lazy(() => import("./screens/CreateWorkload").then((m) => ({ default: m.CreateWorkload })));
const Images = lazy(() => import("./screens/Images").then((m) => ({ default: m.Images })));
const Build = lazy(() => import("./screens/Build").then((m) => ({ default: m.Build })));
const Volumes = lazy(() => import("./screens/Volumes").then((m) => ({ default: m.Volumes })));
const Secrets = lazy(() => import("./screens/Secrets").then((m) => ({ default: m.Secrets })));
const Backups = lazy(() => import("./screens/Backups").then((m) => ({ default: m.Backups })));
const Declarativo = lazy(() => import("./screens/Declarativo").then((m) => ({ default: m.Declarativo })));
const Studio = lazy(() => import("./screens/Studio").then((m) => ({ default: m.Studio })));
const Networks = lazy(() => import("./screens/Networks").then((m) => ({ default: m.Networks })));
const Events = lazy(() => import("./screens/Events").then((m) => ({ default: m.Events })));
// Explorador de logs unificado (§7): stream pesado por recurso num chunk próprio.
const Logs = lazy(() => import("./screens/Logs").then((m) => ({ default: m.Logs })));
const Files = lazy(() => import("./screens/Files").then((m) => ({ default: m.Files })));
// IDE integrado (§10): carrega o Monaco (pesado) só quando se entra na tela —
// o editor e os seus workers ficam num CHUNK PRÓPRIO, fora do bundle inicial.
const Editor = lazy(() => import("./screens/Editor").then((m) => ({ default: m.Editor })));
const Capabilities = lazy(() => import("./screens/Capabilities").then((m) => ({ default: m.Capabilities })));
const Settings = lazy(() => import("./screens/Settings").then((m) => ({ default: m.Settings })));
const Workspaces = lazy(() => import("./screens/Platform").then((m) => ({ default: m.Workspaces })));
const Kubernetes = lazy(() => import("./screens/Platform").then((m) => ({ default: m.Kubernetes })));
const Registries = lazy(() => import("./screens/Platform").then((m) => ({ default: m.Registries })));
const Extensions = lazy(() => import("./screens/Platform").then((m) => ({ default: m.Extensions })));

function ScreenLoading() {
  return (
    <div role="status" aria-live="polite" style={{ padding: 24, color: "var(--mut)", fontSize: 13 }}>
      A carregar…
    </div>
  );
}

type Pending = { argv: Argv; label: string; risk: RiskLevel; resolve: (ok: boolean) => void };

// Eventos do engine que merecem uma notificação NATIVA: morte/OOM de workloads e
// erros. `oom`/`oom-kill` e `error` são sempre críticos; `die` só quando saiu mal
// (código != 0 no detalhe), para não notificar paragens normais.
const CRITICAL_ACTIONS = new Set(["oom", "oom-kill", "error", "fail", "failed"]);
function isCriticalEvent(e: EngineEvent): boolean {
  const action = e.action.toLowerCase();
  if (CRITICAL_ACTIONS.has(action)) return true;
  if (action === "die" || action === "died" || action === "exited") {
    // "exit code 0" / "exited (0)" = saída limpa → não notifica.
    const d = (e.detail ?? "").toLowerCase();
    return !/\b0\b/.test(d) || /oom|error|erro/.test(d);
  }
  return false;
}

function criticalTitle(e: EngineEvent): string {
  const a = e.action.toLowerCase();
  if (a.includes("oom")) return "Sem memória (OOM)";
  if (a === "die" || a === "died" || a === "exited") return "Workload terminou";
  return "Erro no engine";
}

export default function App() {
  const client: DelonixClient = useMemo(() => (isTauri() ? new TauriClient() : new MockClient()), []);
  const [route, setRoute] = useState<Route>({ name: "overview" });
  const [dockOpen, setDockOpen] = useState(false);
  const [dockTab, setDockTab] = useState<DockTab>("logs");
  const [palette, setPalette] = useState(false);
  const [pending, setPending] = useState<Pending | null>(null);
  const [toast, setToast] = useState<{ ok: boolean; text: string } | null>(null);
  const [history, setHistory] = useState<HistoryEntry[]>([]);
  const [sidebarCollapsed, setSidebarCollapsed] = useState<boolean>(() => {
    try { return localStorage.getItem("delonix.sidebar.collapsed") === "1"; } catch { return false; }
  });
  const [namespace, setNamespaceState] = useState<string>(() => {
    try { return localStorage.getItem("delonix.namespace") || "default"; } catch { return "default"; }
  });
  const setNamespace = useCallback((ns: string) => {
    setNamespaceState(ns);
    try { localStorage.setItem("delonix.namespace", ns); } catch { /* sem localStorage (ex.: SSR/testes) */ }
  }, []);

  const openDock = useCallback((t: DockTab) => { setDockTab(t); setDockOpen(true); }, []);
  const notifyToast = useCallback((text: string, ok = true) => setToast({ ok, text }), []);

  const toggleSidebar = useCallback(() => {
    setSidebarCollapsed((c) => {
      const next = !c;
      try { localStorage.setItem("delonix.sidebar.collapsed", next ? "1" : "0"); } catch { /* sem localStorage (ex.: SSR/testes) */ }
      return next;
    });
  }, []);

  // Núcleo partilhado: confirma segundo o risco, corre `fn` (CLI ou node.v1),
  // regista no histórico e mostra o resultado. `argv` é só para a confirmação e
  // o registo; `fn` é quem faz o trabalho e devolve ok/stderr/código.
  const actCore = useCallback(async (
    label: string,
    risk: RiskLevel,
    command: string,
    confirmArgv: Argv | null,
    fn: () => Promise<{ ok: boolean; stderr?: string; code?: number }>,
  ) => {
    let confirm = false;
    if (risk === "DISRUPTIVE" || risk === "DESTRUCTIVE") {
      confirm = await new Promise<boolean>((resolve) => setPending({ argv: confirmArgv ?? [], label, risk, resolve }));
      setPending(null);
      if (!confirm) return false;
    }
    try {
      const r = await fn();
      setHistory((h) => [{ at: new Date(), label, command, ok: r.ok }, ...h].slice(0, 200));
      // Erro ESTRUTURADO: normaliza o stderr (+ código) numa mensagem acionável
      // (código DX, hint, sem ruído INFO) em vez do stderr cru / "código N".
      setToast({ ok: r.ok, text: r.ok ? `${label} · feito` : `${label} falhou: ${describeCliError(r.stderr ?? "", r.code)}` });
      return r.ok;
    } catch (e) {
      setHistory((h) => [{ at: new Date(), label, command, ok: false }, ...h]);
      // Rejeição do invoke (inclui o marcador de TIMEOUT do backend): também
      // passa pelo normalizador, por isso um timeout aparece como tal.
      setToast({ ok: false, text: describeCliError(String(e)) });
      return false;
    }
  }, []);

  const act = useCallback(async (argv: Argv, label: string) => {
    const risk = (await client.risk(argv)) ?? "READ";
    return actCore(label, risk, show(argv), argv, (confirmed => () => client.run(argv, confirmed))(risk === "DISRUPTIVE" || risk === "DESTRUCTIVE"));
  }, [client, actCore]);

  // Como `act`, mas corre uma operação node.v1 (`fn`) em vez de um argv do CLI.
  // Uma `fn` que lança conta como falha; o `label` dá a confirmação e o registo.
  const actRun = useCallback(async (label: string, risk: RiskLevel, fn: () => Promise<unknown>) => {
    return actCore(label, risk, label, null, async () => {
      await fn();
      return { ok: true };
    });
  }, [actCore]);

  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(null), 4500);
    return () => clearTimeout(t);
  }, [toast]);

  // Notificações nativas do SO em eventos CRÍTICOS do stream do engine. Só sob
  // runtime vivo (no duplo local os eventos são sintéticos). Dedup por recurso
  // (30 s) e intervalo mínimo global (5 s) para não floodar o utilizador.
  useEffect(() => {
    if (!client.live) return;
    let stop: (() => void) | undefined;
    let cancelled = false;
    const lastPerKey = new Map<string, number>();
    let lastAny = 0;
    void client
      .events((e) => {
        if (!isCriticalEvent(e)) return;
        const now = Date.now();
        const key = `${e.kind}/${e.name}/${e.action.toLowerCase()}`;
        if (now - (lastPerKey.get(key) ?? 0) < 30_000) return;
        if (now - lastAny < 5_000) return;
        lastPerKey.set(key, now);
        lastAny = now;
        void notify(`${criticalTitle(e)} · ${e.name || e.kind}`, e.detail || `${e.kind} ${e.action}`);
      })
      .then((s) => { if (cancelled) s(); else stop = s; });
    return () => { cancelled = true; stop?.(); };
  }, [client]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const mod = e.ctrlKey || e.metaKey;
      if (mod && e.key.toLowerCase() === "k") { e.preventDefault(); setPalette((p) => !p); }
      if (mod && e.key === "`") { e.preventDefault(); setDockOpen((o) => !o); }
      if (mod && e.key.toLowerCase() === "n") { e.preventDefault(); setRoute({ name: "create" }); }
      if (mod && e.key.toLowerCase() === "b") { e.preventDefault(); toggleSidebar(); }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [toggleSidebar]);

  // Descoberta de versão/capacidades do engine: UMA leitura ao arrancar
  // (everyMs=0, sem polling), partilhada por chave no resourceStore. Exposta no
  // contexto para a StatusBar/ContextPicker.
  const engine = useResource(["engine"], () => client.engine(), 0).data;

  // O reencaminhamento das portas publicadas para o `localhost` deste Mac vive
  // AQUI, no shell, e não num ecrã: a chamada é a passagem de reconciliação
  // (abre o que falta, fecha o que sobra), por isso tem de correr onde quer
  // que a pessoa esteja. Montada num ecrã, um container criado enquanto se
  // está nas Imagens nunca ficaria alcançável. A Visão geral lê a MESMA chave
  // e por isso partilha este sondador, não cria um segundo.
  useResource("forwards", () => client.forwards(), 5000);

  const ctx: AppCtx = { client, engine: engine ?? null, route, go: setRoute, openDock, openPalette: () => setPalette(true), act, actRun, history, sidebarCollapsed, toggleSidebar, toast: notifyToast, namespace, setNamespace };

  const screen = (() => {
    switch (route.name) {
      case "overview": return <Overview />;
      case "workspaces": return <Workspaces />;
      case "workloads": return <Workloads />;
      case "workload": return <WorkloadDetail id={route.id} />;
      case "create": return <CreateWorkload />;
      case "images": return <Images />;
      case "build": return <Build />;
      case "volumes": return <Volumes />;
      case "secrets": return <Secrets />;
      case "backups": return <Backups />;
      case "declarative": return <Declarativo />;
      case "studio": return <Studio />;
      case "kubernetes": return <Kubernetes />;
      case "networks": return <Networks />;
      case "registries": return <Registries />;
      case "events": return <Events />;
      case "logs": return <Logs />;
      case "files": return <Files />;
      case "ide": return <Editor initialPath={route.path} />;
      case "capabilities": return <Capabilities />;
      case "extensions": return <Extensions />;
      case "settings": return <Settings section={route.section} />;
    }
  })();

  return (
    <Ctx.Provider value={ctx}>
      <div className="app">
        <TitleBar />
        {!client.live && (
          <div role="status" style={{ padding: "4px 14px", background: "var(--warnb)", color: "var(--warn)", fontSize: 12, borderBottom: "1px solid var(--warn-line)" }}>
            Modo de desenvolvimento (sem Tauri): dados do duplo local, não do runtime vivo.
          </div>
        )}
        <div className="body">
          <Sidebar />
          {/* A 2.ª coluna aparece com a área que tem secções e desaparece com
              ela — ver components/SubNav.tsx. */}
          <SubNav />
          <main className="main">
            {/* `.page` dá o gutter da janela, centra e limita a largura legível.
                Barreira por rota: um crash numa tela mostra um fallback
                acionável em vez de tela branca; a chave reinicia a barreira ao
                navegar. O Suspense cobre o carregamento do chunk lazy. */}
            <div className="page">
              <ErrorBoundary key={route.name}>
                <Suspense fallback={<ScreenLoading />}>{screen}</Suspense>
              </ErrorBoundary>
            </div>
          </main>
        </div>
        <BottomDock tab={dockTab} open={dockOpen} setTab={setDockTab} setOpen={setDockOpen} />
        <StatusBar />
      </div>
      {palette && <CommandPalette onClose={() => setPalette(false)} />}
      {pending && <ConfirmDialog argv={pending.argv} label={pending.label} risk={pending.risk} onAnswer={pending.resolve} />}
      {toast && (
        <div className="toast" role="status" style={{ borderLeft: `2px solid ${toast.ok ? "var(--ok)" : "var(--bad)"}` }}>
          {toast.text}
        </div>
      )}
    </Ctx.Provider>
  );
}
