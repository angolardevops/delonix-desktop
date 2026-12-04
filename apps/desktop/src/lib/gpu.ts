// O GPU, do lado da app.
//
// **Porquê isto existe.** O motor sabe expor GPUs a um container desde sempre
// — `--gpus nvidia|all|dri` na CLI, `devices: ["nvidia.com/gpu=all"]` no
// contrato `delonix.node.v1` (`ContainerSpec.devices`, campo 17) — e publica a
// capacidade no catálogo com o nome `container.gpu.cdi`. A app não mostrava
// nada: numa auditoria a 2026-12-03, ZERO ocorrências de `gpu` em todo o
// frontend. Uma capacidade que o motor tem e a app esconde é, para quem usa a
// app, uma capacidade que não existe.
//
// **E não se esconde quando o anfitrião não a tem.** Esconder ensina que não
// existe; mostrar como se funcionasse mente. O caminho é o que o resto desta
// app já faz com o `vm.create`: mostrar, e dizer o estado com a razão que o
// MOTOR deu. Medido no nó do convidado a 2026-12-04:
//
//     compute/linux  container.gpu.cdi  unavailable-on-host
//       "nvidia-ctk not installed: no CDI spec can exist"
//
// e um pedido mesmo assim é recusado pelo motor, fail-closed, com o comando
// que o resolve (DX-1902, medido contra o nó a sério).

import type { CapabilityLabel, ProviderReport } from "./types";

/// O nome no catálogo do motor. Uma constante porque é um contrato: se o
/// catálogo o renomear, é aqui que se muda e o teste ao lado denuncia.
export const GPU_CAPABILITY = "container.gpu.cdi";

/// O que o utilizador pode escolher. Só uma opção além de «nenhuma», e isso é
/// deliberado: o `nvidia.com/gpu=all` do CDI é o único pedido que o contrato
/// exprime SEM aproximação. O `--gpus dri` e o `--gpus all` da CLI não têm
/// equivalente em CDI, e oferecê-los aqui seria mandar pelo contrato uma coisa
/// diferente da que o rótulo promete.
export type GpuChoice = "none" | "nvidia";

export interface GpuState {
  /// `true` quando o anfitrião serve o pedido. Só então o controlo é usável.
  usable: boolean;
  /// A razão, nas palavras do motor. Vazia quando não há nada a dizer.
  reason: string;
  /// O estado do catálogo, ou `null` quando nenhum provider o reporta — que
  /// NÃO é o mesmo que «não funciona»: é «ainda não sei».
  state: CapabilityLabel | null;
}

/// Lê o estado do GPU no catálogo que a app já recebe.
///
/// Entre vários providers vence o MELHOR estado: o `container.gpu.cdi` é
/// reportado por todos os de compute, e os de VM dizem `unsupported-by-provider`
/// («containers are the Linux provider's») — deixar essa resposta ganhar seria
/// dizer que o anfitrião não tem GPU por causa de um provider que nem corre
/// containers.
export function gpuState(providers: ProviderReport[]): GpuState {
  const rows = providers
    .filter((p) => p.kind === "compute")
    .flatMap((p) => p.capabilities)
    .filter((c) => c.name === GPU_CAPABILITY);

  if (rows.length === 0) return { usable: false, reason: "", state: null };

  const melhor =
    rows.find((c) => c.state === "supported") ??
    rows.find((c) => c.state === "partial") ??
    rows.find((c) => c.state === "unavailable-on-host") ??
    rows.find((c) => c.state === "requires-external-component") ??
    rows[0];

  const usable = melhor.state === "supported" || melhor.state === "partial";
  return { usable, reason: usable ? "" : melhor.detail, state: melhor.state };
}

/// O que vai no `ContainerSpec.devices` do contrato.
///
/// `nvidia.com/gpu=all` e não `=0`: pedir «as que houver» é o que a escolha
/// diz, e fixar um índice escolheria por quem pediu.
export function gpuDevices(choice: GpuChoice): string[] {
  return choice === "nvidia" ? ["nvidia.com/gpu=all"] : [];
}

/// O que vai no `--gpus` da CLI equivalente. Vazio quando não há pedido.
export function gpuFlag(choice: GpuChoice): string {
  return choice === "nvidia" ? "nvidia" : "";
}
