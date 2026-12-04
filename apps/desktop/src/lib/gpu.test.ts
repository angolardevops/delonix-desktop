import { describe, expect, it } from "vitest";
import { GPU_CAPABILITY, gpuDevices, gpuFlag, gpuState } from "./gpu";
import type { ProviderReport } from "./types";

// A forma real, medida no nó do convidado a 2026-12-04 — não inventada:
//
//   compute/cloud-hypervisor  container.gpu.cdi  unsupported-by-provider
//     "a VM provider; containers are the Linux provider's"
//   compute/libvirt           container.gpu.cdi  unsupported-by-provider
//   compute/proxmox           container.gpu.cdi  unsupported-by-provider
//   compute/linux             container.gpu.cdi  unavailable-on-host
//     "nvidia-ctk not installed: no CDI spec can exist"
const prov = (id: string, state: ProviderReport["capabilities"][0]["state"], detail: string): ProviderReport => ({
  id, kind: "compute", available: true, catalogVersion: "1.4.0",
  capabilities: [{ name: GPU_CAPABILITY, state, detail }],
});

const NO_DO_CONVIDADO: ProviderReport[] = [
  prov("cloud-hypervisor", "unsupported-by-provider", "a VM provider; containers are the Linux provider's"),
  prov("libvirt", "unsupported-by-provider", "a VM provider; containers are the Linux provider's"),
  prov("proxmox", "unsupported-by-provider", "LXC needs its own boundary decision"),
  prov("linux", "unavailable-on-host", "nvidia-ctk not installed: no CDI spec can exist"),
];

describe("gpuState", () => {
  // O caso que esta máquina dá hoje: o anfitrião não serve, e a razão é
  // accionável. É ela que a UI mostra em vez de esconder o controlo.
  it("num anfitrião sem CDI, não é usável e traz a razão do motor", () => {
    const s = gpuState(NO_DO_CONVIDADO);
    expect(s.usable).toBe(false);
    expect(s.state).toBe("unavailable-on-host");
    expect(s.reason).toContain("nvidia-ctk");
  });

  // O defeito que isto evita: os três providers de VM dizem
  // «unsupported-by-provider» porque containers não são deles. Se a pior
  // resposta ganhasse, a app diria que o anfitrião não tem GPU por causa de
  // um provider que nem corre containers.
  it("o provider que corre containers é que decide, não os de VM", () => {
    const s = gpuState(NO_DO_CONVIDADO);
    expect(s.reason).not.toContain("VM provider");
  });

  it("num anfitrião com CDI, é usável e não há nada a dizer", () => {
    const com = [...NO_DO_CONVIDADO.slice(0, 3), prov("linux", "supported", "e2e: --gpus nvidia")];
    const s = gpuState(com);
    expect(s.usable).toBe(true);
    expect(s.reason).toBe("");
  });

  it("`partial` também conta como usável", () => {
    const s = gpuState([prov("linux", "partial", "medido só no caminho CUDA")]);
    expect(s.usable).toBe(true);
  });

  // «Ainda não sei» não é «não funciona»: enquanto o catálogo não chega, a UI
  // não pode afirmar nada — e `state: null` é o que lho diz.
  it("sem catálogo, o estado é desconhecido e não um não", () => {
    expect(gpuState([])).toEqual({ usable: false, reason: "", state: null });
  });

  it("ignora capacidades de outro nome e providers que não são de compute", () => {
    const outros: ProviderReport[] = [
      { id: "linux", kind: "network", available: true, catalogVersion: "1.4.0",
        capabilities: [{ name: GPU_CAPABILITY, state: "supported", detail: "" }] },
      { id: "linux", kind: "compute", available: true, catalogVersion: "1.4.0",
        capabilities: [{ name: "container.run", state: "supported", detail: "" }] },
    ];
    expect(gpuState(outros).state).toBe(null);
  });
});

describe("o que se envia", () => {
  // O nome CDI exacto que o motor aceitou no nó a sério (DX-1902 veio DEPOIS
  // de o reconhecer, não por não o perceber).
  it("nvidia vira o nome CDI do contrato", () => {
    expect(gpuDevices("nvidia")).toEqual(["nvidia.com/gpu=all"]);
    expect(gpuFlag("nvidia")).toBe("nvidia");
  });

  it("nenhuma não envia nada, nem no contrato nem na CLI", () => {
    expect(gpuDevices("none")).toEqual([]);
    expect(gpuFlag("none")).toBe("");
  });
});
