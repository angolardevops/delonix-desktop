import { describe, expect, it } from "vitest";
import { ROUTE_NAMES } from "../app/context";
import { NAV, NOT_IN_NAV, areaOf, routesInNav, sectionsOf } from "./nav";

describe("a árvore de navegação", () => {
  // O que esta reorganização promete: 20 destinos passam a caber num carril
  // curto SEM nenhum deles deixar de ser alcançável.
  it("não perde nenhuma rota: toda ela está na árvore ou declarada fora dela", () => {
    const naArvore = new Set(routesInNav());
    const semSitio = ROUTE_NAMES.filter((n) => !naArvore.has(n) && !(n in NOT_IN_NAV));
    expect(semSitio, `rotas sem lugar na navegação: ${semSitio.join(", ")}`).toEqual([]);
  });

  it("uma exclusão é uma decisão, com a razão escrita", () => {
    for (const [rota, razao] of Object.entries(NOT_IN_NAV)) {
      expect(ROUTE_NAMES as readonly string[]).toContain(rota);
      expect(razao.length, `a exclusão de ${rota} não diz porquê`).toBeGreaterThan(20);
    }
  });

  it("nenhuma rota está na árvore e fora dela ao mesmo tempo", () => {
    const duplas = routesInNav().filter((n) => n in NOT_IN_NAV);
    expect(duplas, `declaradas nos dois sítios: ${duplas.join(", ")}`).toEqual([]);
  });

  it("nenhuma rota aparece duas vezes", () => {
    const vistas = routesInNav();
    const repetidas = vistas.filter((n, i) => vistas.indexOf(n) !== i);
    expect(repetidas, `repetidas: ${repetidas.join(", ")}`).toEqual([]);
  });

  // O ponto da mudança, em número. Se um dia o carril voltar a crescer, é aqui
  // que se vê — e é aqui que se decide, em vez de acontecer.
  it("o carril é curto: no máximo 9 áreas", () => {
    expect(NAV.length).toBeLessThanOrEqual(9);
    expect(NAV.length).toBeGreaterThan(0);
  });

  it("uma área ou é um destino ou tem secções, nunca as duas nem nenhuma", () => {
    for (const a of NAV) {
      const eDestino = !!a.route;
      const temSeccoes = !!a.children?.length;
      expect(eDestino !== temSeccoes, `a área '${a.id}' tem route=${eDestino} e children=${temSeccoes}`).toBe(true);
    }
  });

  it("cada área tem id único", () => {
    const ids = NAV.map((a) => a.id);
    expect(new Set(ids).size).toBe(ids.length);
  });
});

describe("areaOf", () => {
  it("encontra a área de um destino e de uma secção", () => {
    expect(areaOf("overview")).toBe("overview");
    expect(areaOf("build")).toBe("images");
    expect(areaOf("secrets")).toBe("data");
    expect(areaOf("settings")).toBe("system");
  });

  // Sem isto, abrir o detalhe de um workload apagava a marca do carril e a
  // segunda coluna desaparecia por baixo de quem estava a usá-la.
  it("o detalhe e a criação de um workload continuam na área Workloads", () => {
    expect(areaOf("workload")).toBe("workloads");
    expect(areaOf("create")).toBe("workloads");
  });
});

describe("sectionsOf", () => {
  it("dá as secções de uma área que as tem", () => {
    expect(sectionsOf("build").map((s) => s.route.name)).toEqual(["images", "build", "registries"]);
  });

  it("dá vazio para uma área sem segunda coluna", () => {
    expect(sectionsOf("overview")).toEqual([]);
    expect(sectionsOf("networks")).toEqual([]);
  });
});
