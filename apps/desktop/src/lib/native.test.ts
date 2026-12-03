import { beforeEach, describe, expect, it } from "vitest";
import { platformName, resetPlatformProbe } from "./native";

describe("platformName", () => {
  beforeEach(() => resetPlatformProbe());

  // A regra de segurança: «não sei» NUNCA pode ler-se como «é um Mac». Quem
  // consome isto esconde os botões de janela quando a resposta é `macos`, e
  // num Windows sem semáforos uma janela sem botões não se fecha.
  it("fora do Tauri devolve vazio, que não é um Mac", async () => {
    const p = await platformName();
    expect(p).toBe("");
    expect(p === "macos").toBe(false);
  });

  it("memoiza: a resposta não muda enquanto a app corre", async () => {
    const a = await platformName();
    const b = await platformName();
    expect(a).toBe(b);
  });
});
