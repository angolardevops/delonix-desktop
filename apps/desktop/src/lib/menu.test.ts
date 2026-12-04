import { describe, expect, it } from "vitest";
import type { Route } from "../app/context";
import { MENU_EVENT, menuHandlers, type MenuContext } from "./menu";

// O ficheiro Rust é a FONTE dos ids: é ele que monta o menu e emite o evento.
//
// Entra pelo `?raw` do Vite e não pelo `node:fs` de propósito: o `tsconfig`
// desta app não tem os tipos do Node (e acrescentá-los seria uma dependência
// nova para um teste), enquanto o `vite/client` — já referenciado em
// `vite-env.d.ts` — declara o `?raw`. O import vive só neste ficheiro de
// teste, por isso não entra no bundle.
import rust from "../../src-tauri/src/menu.rs?raw";

/// Os ids tal como o Rust os declara — `pub const NOME: &str = "id";`.
///
/// O `MENU_EVENT` é excluído pelo NOME e não pelo valor: tem a mesma forma de
/// declaração mas é o nome do evento, não um item. Foi o próprio teste que o
/// apanhou — a primeira versão deste extractor exigia um tratador para
/// `dlx-menu`.
function idsDoRust(): string[] {
  return [...rust.matchAll(/^pub const ([A-Z_]+): &str = "([a-z0-9-]+)";$/gm)]
    .filter((m) => m[1] !== "MENU_EVENT")
    .map((m) => m[2]);
}

const vazio = (): void => {};
const ctx: MenuContext = {
  go: (_: Route) => {},
  openDock: () => {},
  openPalette: vazio,
  about: vazio,
  copyDocs: vazio,
  reload: vazio,
};

describe("o menu nativo e o frontend falam a mesma língua", () => {
  // O caso que importa: um item novo no menu nativo sem tratador deste lado é
  // um item que não faz nada, sem erro nem aviso.
  it("todo o id que o Rust declara tem tratador aqui", () => {
    const tratados = new Set(Object.keys(menuHandlers(ctx)));
    const semTratador = idsDoRust().filter((id) => !tratados.has(id));
    expect(semTratador, `ids do menu nativo sem tratador: ${semTratador.join(", ")}`).toEqual([]);
  });

  // E o inverso, que é mais barato mas igualmente silencioso: um tratador para
  // um id que o menu já não emite é código que ninguém chama.
  it("nenhum tratador aqui sobra do lado do Rust", () => {
    const doRust = new Set(idsDoRust());
    const aMais = Object.keys(menuHandlers(ctx)).filter((id) => !doRust.has(id));
    expect(aMais, `tratadores sem item no menu nativo: ${aMais.join(", ")}`).toEqual([]);
  });

  // Sem isto o extractor podia passar a ler zero ids e os dois testes acima
  // passariam por não comparar nada — um portão que não vê o que devia barrar.
  it("o extractor lê mesmo o ficheiro Rust", () => {
    expect(idsDoRust().length).toBeGreaterThan(10);
    expect(idsDoRust()).toContain("new-workload");
  });

  it("o nome do evento é o mesmo dos dois lados", () => {
    expect(rust).toContain(`pub const MENU_EVENT: &str = "${MENU_EVENT}";`);
  });
});
