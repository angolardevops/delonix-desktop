import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { Icon } from "../components/Icon";

// Isto não lê o código-fonte: RENDERIZA o componente e olha para o que sai.
// (Sem JSX porque a suite só inclui `*.test.ts`; o `createElement` dá o mesmo.)
const html = (size?: number) => renderToStaticMarkup(createElement(Icon, { name: "workloads", size }));

describe("o tamanho de um ícone é o que o chamador pede", () => {
  it("o tamanho vai em `style`, que ganha a qualquer regra CSS", () => {
    // Medido num browser real a 2026-12-04: com `.ic { width: 16px }`, um
    // `<svg class="ic" width="13">` desenhava 16,0 e um `width="22"` também.
    // Um atributo de apresentação perde para QUALQUER regra do autor, e foi
    // assim que 136 chamadas `<Icon size={...}>` ficaram sem efeito nenhum.
    // Em `style` inline a prop ganha mesmo que a regra volte: o defeito deixa
    // de ser possível, em vez de ficar só detectável.
    const s = html(13);
    expect(s).toMatch(/style="[^"]*width:13px/);
    expect(s).toMatch(/style="[^"]*height:13px/);
  });

  it("o atributo continua lá, para quem lê o SVG fora de um browser", () => {
    expect(html(13)).toMatch(/width="13"/);
  });

  it("sem pedido, 16 — e o mesmo número nos dois sítios", () => {
    const s = html();
    expect(s).toMatch(/width="16"/);
    expect(s).toMatch(/style="[^"]*width:16px/);
  });

  it("um tamanho diferente sai mesmo diferente", () => {
    // Antes isto era indistinguível: ambos desenhavam 16.
    expect(html(12)).not.toEqual(html(20));
    expect(html(20)).toMatch(/style="[^"]*width:20px/);
  });
});
