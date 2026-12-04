import { describe, expect, it } from "vitest";
import { isOom, runState } from "./hooks";
import { phaseToStatus } from "./tauriClient";

// As formas são as MEDIDAS no motor 0.2.1 (2026-12-04), lidas do contrato
// `delonix.node.v1` pelo socket do node-api — não amostras inventadas.
describe("o estado de um workload não se contradiz", () => {
  it("um container morto é Dead, não «Exited»", () => {
    // Medido: phase=DEAD, exit_code=None, reason='Crashed'. Antes isto saía
    // `Exited (?) Crashed` — duas coisas contraditórias no mesmo crachá.
    expect(phaseToStatus({ phase: "CONTAINER_PHASE_DEAD", exit_code: null, reason: "Crashed" }))
      .toBe("Dead (Crashed)");
  });

  it("não inventa um código que o motor não deu", () => {
    const s = phaseToStatus({ phase: "CONTAINER_PHASE_DEAD", exit_code: null, reason: "Crashed" });
    // O `(?)` lê-se como falha da interface, não como um facto.
    expect(s).not.toContain("(?)");
  });

  it("um container que saiu sem código usa a palavra do motor", () => {
    // O `container ps` do motor escreve `Exited (unknown)`; a app dizia `(?)`.
    expect(phaseToStatus({ phase: "CONTAINER_PHASE_EXITED", exit_code: null, reason: "" }))
      .toBe("Exited (unknown)");
  });

  it("um container que saiu limpo continua como estava", () => {
    // Medido: phase=EXITED, exit_code=0, reason='Completed'.
    expect(phaseToStatus({ phase: "CONTAINER_PHASE_EXITED", exit_code: 0, reason: "Completed" }))
      .toBe("Exited (0) Completed");
  });

  it("as fases vivas não mudaram", () => {
    expect(phaseToStatus({ phase: "CONTAINER_PHASE_RUNNING" })).toBe("Running");
    expect(phaseToStatus({ phase: "CONTAINER_PHASE_CREATED" })).toBe("Created");
    expect(phaseToStatus({ phase: "CONTAINER_PHASE_PAUSED" })).toBe("Paused");
  });

  it("o código entra sempre que existe, para o detetor de OOM o ver", () => {
    expect(phaseToStatus({ phase: "CONTAINER_PHASE_DEAD", exit_code: 137, reason: "OOMKilled" }))
      .toBe("Dead (137) OOMKilled");
    expect(isOom("Dead (137) OOMKilled")).toBe(true);
  });
});

describe("runState classifica o que correu mal como erro", () => {
  it("um container morto é ERRO, não «parado»", () => {
    // Antes caía em "stopped": o teste pedia DÍGITOS (`exited (N)`) e um
    // morto sem código não os tem. Um workload que rebentou aparecia como
    // simplesmente parado.
    expect(runState("Dead (Crashed)")).toBe("error");
    expect(runState("Dead")).toBe("error");
    expect(runState("Dead (137) OOMKilled")).toBe("error");
  });

  it("um código ausente NÃO vira erro inventado", () => {
    // O motor está a dizer que não capturou o código. Chamar-lhe erro seria
    // afirmar a falha que ele se recusou a afirmar.
    expect(runState("Exited (unknown)")).toBe("stopped");
  });

  it("o que já funcionava continua", () => {
    expect(runState("Running")).toBe("running");
    expect(runState("Up 19 hours")).toBe("running");
    expect(runState("Exited (0) Completed")).toBe("stopped");
    expect(runState("Exited (137)")).toBe("error");
    expect(runState("Created")).toBe("stopped");
  });
});

describe("o detetor de OOM", () => {
  it("vê o código e a palavra do motor", () => {
    expect(isOom("Dead (137) OOMKilled")).toBe(true);
    expect(isOom("Exited (137)")).toBe(true);
    // Medido: o `container ps` escreve isto, sem código nenhum.
    expect(isOom("Dead (OOMKilled)")).toBe(true);
  });

  it("não vê OOM onde não há", () => {
    expect(isOom("Dead (Crashed)")).toBe(false);
    expect(isOom("Exited (0) Completed")).toBe(false);
    expect(isOom("Running")).toBe(false);
    // Um `(1370)` não é um `(137)`.
    expect(isOom("Exited (1370)")).toBe(false);
  });
});
