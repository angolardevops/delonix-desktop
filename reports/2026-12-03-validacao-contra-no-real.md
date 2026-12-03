# Validação contra um nó Delonix a sério — 2026-12-03

Todos os PRs deste repositório que tocam o nó falso trazem a mesma ressalva: *«as
respostas do falso foram escritas à mão a partir da mesma leitura do contrato que
fez o cliente, e os dois concordarem é consistência, não evidência»*. Este
relatório é a medição que fecha essa ressalva, e **encontrou um bug real**.

## O que correu, e onde

| | |
|---|---|
| Host | macOS 15.5, Apple Silicon, `kern.hv_support: 1` |
| Convidado | Debian 13 `genericcloud` arm64, kernel `6.12.118+deb13-cloud-arm64` |
| Como | `delonix-machine` (ADR-0036) sobre Virtualization.framework, com assinatura ad-hoc |
| Motor | `delonix 0.2.1`, commit `9f8745b70`, construído 2026-11-27 |
| Nó | `delonix serve node-api --addr unix:///tmp/… --idle-timeout 0` |
| Lido com | `curl --unix-socket` dentro do convidado |

Não foi preciso descarregar imagem nenhuma: o convidado já existia e estava a
correr. O estado que este exercício criou (um volume) foi apagado no fim, o
socket removido e o processo morto; os contentores que já lá estavam não foram
tocados.

## O bug: o `state` de uma operação tem prefixo

Uma criação de volume devolveu **200** com `location` e um header `link`:

```json
{"create_time":"2026-12-03T12:20:34.902+00:00","end_time":"2026-12-03T12:20:34.920+00:00",
 "id":"op-428e8e3b86900814","progress_message":"done","progress_percent":100,
 "request_id":"","state":"OPERATION_STATE_SUCCEEDED",
 "target":"Volume/default/validacao-dlx","trace_id":"","verb":"create"}
```

O nó falso emitia `"state":"SUCCEEDED"` e `"state":"RUNNING"` — as palavras que o
ADR-0042 usa para descrever o que o motor escreve no registo —, e **nove
asserções** em três ficheiros afirmavam essa forma. Passavam todas contra o
falso; nenhuma passaria contra um nó verdadeiro.

O que torna isto instrutivo: as fases de VM do mesmo falso já usavam a forma com
prefixo (`VIRTUAL_MACHINE_PHASE_RUNNING`) desde o primeiro commit. Só as
operações levaram a forma nua, e nada o apanhou porque o único juiz era o próprio
falso.

E o `target` vem **qualificado** — `Volume/default/validacao-dlx`, não um nome nu.

## O que a validação confirmou que estava certo

- **`GET /v1/operations/{id}`**, a rota acrescentada ao cliente, responde `200`
  com a forma que ele lê. Sem namespace, como estava escrito.
- Uma operação inexistente é **404**.
- `ApiRoot` e `NodeInfo` batem com os tipos do cliente — e o nó é mais rico:
  traz `generation`, `observed_generation`, `labels`, `taints`, `unschedulable`,
  `links` e `api_version`, que o modelo ignora sem erro.
- `quota_bytes: "0"` — int64 como string, a convenção que o cliente já testava.

## O que se aprendeu e ainda não está implementado

- **O envelope do `ListOperations`**, que o PR #13 recusou adivinhar:

  ```json
  {"operations":[…],"page":{"next_page_token":""},"links":[…]}
  ```

- **Os erros são estruturados**, e o cliente achata o corpo todo em `detail`:

  ```json
  {"code":"DX_NOT_FOUND","detail":"no such operation 'op-que-nunca-existiu'",
   "dx":"DX-4000","exit":4,"grpc_status":5,"status":404,
   "type":"https://ngolacloud.github.io/delonix/codigos.html#DX-4000"}
  ```

  Nada se perde para uma pessoa — o `detail` do cliente leva o corpo inteiro —
  mas o código legível por máquina e o URL da documentação ficam sem uso.

- **A regra «desconhecido nunca é zero», medida.** A lista de volumes traz
  `UsageMeasured = CONDITION_STATUS_UNKNOWN`, razão `NotMeasuredInList`, com a
  mensagem *«a list does not walk the data; read the volume by name»*.

- O nó a sério manda também um header `link` (RFC 8288) com `self`,
  `collection` e `target`; o falso só manda `Location`.

- O `spec` de uma rede não tem `driver`: é `topology`, `ipv4_cidr`, `overlay`,
  `extensions`.

- A raiz **não anuncia `virtualmachines`** (nem `containers`). O falso anuncia, e
  por isso serve rotas de VM que um nó de hoje responderia 501.

## O que isto NÃO prova

Foram medidas as **formas**, lidas com `curl` dentro do convidado. O **caminho de
código do cliente** contra um nó a sério continua sem prova: para isso falta a
perna `tcp://` com TLS mútuo, que é como um macOS chega a um nó Linux. O nó
suporta-a (`--tls-cert`, `--tls-key`, `--tls-client-ca`, com CRL e política de
autorização) e a PKI tem ferramentas próprias (`delonix node-ca init`,
`delonix serve node-enroll`, ADR-0097).
