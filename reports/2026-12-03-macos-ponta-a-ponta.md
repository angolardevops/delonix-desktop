# macOS, ponta a ponta — medido a 2026-12-03

O que este relatório fecha: até aqui o macOS era a plataforma onde **a janela
nunca tinha sido compilada por nenhum CI** e onde **o caminho de código do
cliente nunca tinha falado com um nó a sério**. As duas coisas estão agora
medidas, e as duas tinham uma causa mais simples do que parecia.

## A máquina

| | |
|---|---|
| Host | macOS 15 (Darwin 24.5.0), arm64 |
| rustc | 1.96.0 (ac68faa20 2026-05-25) |
| node | v26.13.1 · npm 11.x |
| protoc | libprotoc 36.2 (homebrew) |
| Cliente macOS | `delonix` = `delonix-machine` em `~/.local/bin` (ADR-0036 fase 2) |
| Convidado | Debian 13 arm64, 5 vCPU / 4 GiB, `192.168.64.6` |
| Engine no convidado | delonix 0.2.1 (`9f8745b70`, 2026-11-27) |

## 1. A janela compila no macOS, e sempre pôde

O `Cargo.toml` de topo e o passo `Build` do CI diziam que
`apps/desktop/src-tauri` entra «quando as deps de sistema Tauri
(libwebkit2gtk-4.1-dev …) estiverem presentes». A frase é verdadeira **no
Linux**, e foi lida como uma propriedade de todas as plataformas — o macOS usa
o WebKit que já traz.

Medido, com o repositório num clone limpo do `develop`:

```
npm ci                                   rc=0
npm run build:web                         rc=0   (✓ built in 12.65s)
cd apps/desktop/src-tauri && cargo build  rc=0   (45.03s, zero libs instaladas)
cargo test                                rc=0   (28 passed, 1 ignored)
cargo clippy --all-targets -- -D warnings rc=101 → UM achado
```

O único achado do clippy: `too_many_arguments (8/7)` em
`stream.rs::node_logs_start`. **Dois** dos oito argumentos são injectados pelo
Tauri (`AppHandle`, `State<NodeLogs>`): a superfície de IPC são os seis que o
`tauriClient.ts` envia. Fica `#[allow]` com a razão escrita, e o clippy limpo.

**E não precisa do frontend.** Medido a frio e não por dedução — com o `../dist`
removido **e** `cargo clean -p delonix-desktop`, para o `build.rs` voltar a
correr de facto (um build incremental não prova um a frio): `rc=0` em 7.2 s. O
`tauri-build` só exige o `frontendDist` quando EMPACOTA. Por isso o job novo
não traz Node.

**O que NÃO entrou, com o número:** `cargo fmt --check` no crate da janela dá
**45** blocos que o rustfmt quer mudar, nenhum deles desta mudança. Arrumá-los
são ~500 linhas sem relação com o macOS; fica a sua issue. As duas edições
desta mudança foram escritas na forma que o rustfmt quer — **44** blocos
depois, portanto um a menos do que encontrou, e nenhum novo.

## 2. Um Mac chega ao nó sem um único certificado

O caminho que estava escrito como «o único transporte que um macOS tem» era o
`tcp://` com TLS mútuo. Existe e é esse para um nó remoto — mas para **o
convidado desta máquina** há um mais curto, e está medido: reencaminhar o socket
Unix do nó por SSH. Aí o `unix://` que o cliente sempre falou passa a existir no
Mac, e **todo** o caminho já provado serve sem mudar uma linha, streams gRPC
incluídos.

A receita inteira, com os números:

```sh
M=~/.local/share/delonix/machines/default        # chave, known_hosts, machine.json
delonix machine ls                               # → ADDRESS do convidado

# no convidado: servir o node-api (socket 0600, SO_PEERCRED)
ssh -i "$M/id_ed25519" -o UserKnownHostsFile="$M/known_hosts" delonix@<addr> \
  'setsid nohup /home/delonix/.local/bin/delonix serve node-api \
     --addr unix:///run/user/1000/dlx.sock >/tmp/na.log 2>&1 </dev/null &'

# no Mac: reencaminhar esse socket para um caminho CURTO
ssh -i "$M/id_ed25519" -o UserKnownHostsFile="$M/known_hosts" \
    -o ExitOnForwardFailure=yes -N -f \
    -L /tmp/dlx-node.sock:/run/user/1000/dlx.sock delonix@<addr>

curl -s --unix-socket /tmp/dlx-node.sock http://localhost/v1/node
```

**O caminho local tem de ser curto, e o erro não o diz.** Com o socket no
directório de scratchpad da sessão (123 caracteres), o `ssh` responde `Bad local
forwarding specification` — que se lê como sintaxe e é o limite de 104 bytes do
`sun_path`. É a mesma armadilha que o `AGENTS.md` do motor já tem escrita para
os testes; aqui aparece do lado do cliente.

## 3. O caminho de código do cliente, de macOS, contra o nó a sério

Não por `curl` à mão: pelo binário `delonix-desktop-proof`, que é o `NodeClient`
e a `CliBridge` do core.

```
DELONIX_NODE_API_ADDR=unix:///tmp/dlx-node.sock DELONIX_BIN=delonix \
  delonix-desktop-proof --run        → rc=0
```

O que ele leu e fez, do Mac:

- `api_version = delonix.node.v1`; **11** recursos na raiz hipermédia (`self`,
  `node`, `health`, `capacity`, `providers`, `networks`, `volumes`,
  `operations`, `openapi`, `docs`, `redoc`);
- `NodeInfo`: `aarch64`, engine `0.2.1`, `rootless=true`,
  `workloads=["container","pod"]`;
- `Health`: **2 de 4** condições OK — `NetworkReady: NftMissing` e
  `CgroupDelegated: NotDelegated` (ver §5);
- **8 providers**, **515** capabilities no histograma de estados
  (`Supported` 86, `UnavailableOnHost` 115, `UnsupportedByProvider` 231,
  `NotImplemented` 45, `Partial` 26, `RequiresExternalComponent` 12);
- e, pela ponte CLI (`delonix` no Mac → convidado), **correu um container a
  sério**: `busybox`, id `edcf6095b1958c03`, `ps` a mostrá-lo `Up 1 second`,
  logs `["tick 1","tick 2","tick 3"]`, limpeza com **0 órfãos**.

## 4. O defeito que isto encontrou, e que vai corrigido

Sem `DELONIX_NODE_API_ADDR`, o `NodeClient::from_env` cai em
`/run/delonix-node.sock` — um caminho que o macOS **não pode** ter. A mensagem
da app era então:

```
node-api indisponível em unix:///run/delonix-node.sock — inicie `delonix serve node-api`
```

Isto manda um utilizador de Mac correr, na máquina dele, o único comando que ali
nunca serve de nada: ele tem de correr DENTRO do convidado. O remédio passa a
depender da plataforma e do endpoint (`node.rs::remedio_de_ligacao`), com teste
que fica VERMELHO sem a correcção — medido:

```
test no_macos_um_socket_nao_manda_correr_o_servidor_nesta_maquina ... FAILED
  mandava correr o servidor no Mac: inicie `delonix serve node-api`
```

Fora do macOS a frase continua palavra por palavra a mesma, e há um teste
`cfg(not(target_os = "macos"))` a exigi-lo.

## 4b. O job novo ficou vermelho na primeira corrida, e o que isso ensinou

Vale ficar escrito, porque a causa não era o macOS nem este código.

O passo do clippy falhou na perna `macos-26` (run 47138147092) com quatro erros
num ficheiro que **não está neste repositório**:

```
error: the `Err`-variant returned from this function is very large
  --> …/out/delonix.node.v1.rs:286
     the `Err`-variant is at least 176 bytes
     = note: `-D clippy::result-large-err` implied by `-D warnings`
```

São os quatro métodos de stream que o `tonic-build` escreve no `OUT_DIR`, e o
`Err` é o `tonic::Status` do tonic. Resolve-se com um `#[allow]` **no módulo do
código gerado** — não no crate, para que um `Err` grande escrito por nós, em
qualquer outro sítio, continue a ser apanhado.

**E o mesmo comando passava nesta máquina.** A causa, medida:

| | |
|---|---|
| local (toolchain activa) | `rustc 1.96.0 (ac68faa20 2026-05-25)` |
| runner (`@stable`) | `rustc 1.100.1 (20ddd0171 2026-11-25)` |
| canal stable publicado | `1.100.1 (20ddd0171 2026-11-25)` |

As duas últimas linhas foram LIDAS, não inferidas: a do runner do log do passo
`Instalar toolchain Rust estável` do job que falhou, e a do canal do
`static.rust-lang.org/dist/channel-rust-stable.toml`. A primeira versão desta
tabela dizia «runner: clippy 0.1.100» por dedução a partir da reprodução local —
certo, como se veio a medir, e ainda assim uma dedução escrita como medida.

Reproduzido na hora com a 1.100.1 que já estava instalada aqui: rc=101, os
mesmos quatro erros. O `result_large_err` ficou mais severo entre as duas, e a
mudança chegou sem ninguém tocar no código.

Duas lições, e a segunda é a que fica:

1. **`-D warnings` sobre uma toolchain que se move não é um portão** — é
   palavra por palavra o argumento que o `ci.yml` já tem escrito para os labels
   dos runners, nunca aplicado à toolchain. **Decidido no mesmo dia**: fica
   fixada em `1.100.1` (que é, medido, exactamente o que o runner instalava), e
   a obrigação que isso compra passa a ser vigiada pelo job `toolchain`, que
   avisa quando sai uma stable nova e barra a incoerência — dois workflows com
   versões diferentes, um que instala sem fixar, ou uma versão que o canal não
   publica. O `release.yml` é fixado na MESMA versão: um portão que mede com um
   compilador e um release que publica com outro é a deriva mais cara que há.
2. **Um portão corrido localmente noutra toolchain não é o portão do CI.** Os
   números do §1 deste relatório foram medidos na 1.96; os do rodapé foram
   remedidos na 1.100.1, que é o que o CI tem. Enquanto a `stable` for o alvo,
   uma validação local que queira dizer algo corre-se com a toolchain do CI —
   é a mesma família de «duas builds com a mesma versão não são a mesma build».

## 5. O que isto NÃO prova

- **A perna `tcp://` com TLS mútuo contra um nó a sério.** As formas estão
  medidas contra o nó falso (35 testes, Windows incluído) e o nó suporta-a
  (`--tls-cert/--tls-key/--tls-client-ca`), mas o caminho de código do cliente
  contra um nó que serve TCP não correu. É o transporte de um nó REMOTO e o
  único que o Windows tem — tem issue.
- **O Linux e o Windows a compilar a janela.** O Linux precisa de uma linha de
  `apt-get` (o `release.yml` já a tem) e o Windows do WebView2; cada um mede-se
  na sua máquina. Têm issue.
- **A janela a abrir.** Isto compila, linta e testa; não abriu a app nem clicou
  nela. O `release.yml` é que empacota (`.dmg`/`.app`), numa tag.
- **O convidado está com duas condições em falta** (`NftMissing`,
  `NotDelegated`): é o aprovisionamento DELE, não desta app, e explica porque é
  que uma rede ou um limite de cgroup falham lá dentro.
- **`delonix machine ls`/`status` não têm saída legível por máquina.** O
  endereço do convidado só sai de uma tabela para humanos, por isso a app não o
  pode descobrir sem a analisar — é o que impede automatizar o reencaminhamento
  de §2. Tem issue.

## 6. Limpeza

O socket reencaminhado, o `ssh -N` e o node-api do convidado foram terminados; o
container de prova limpou-se a si mesmo (0 órfãos) e nada do que já corria no
convidado foi tocado.
