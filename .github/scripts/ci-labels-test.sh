#!/bin/sh
# Teste do verificador de labels (`ci-labels.sh`).
#
# Corre a REGRA A SÉRIO — copia o ficheiro ao lado para árvores de fixture e
# invoca-o — e nunca uma cópia dela. Nenhum caso vai à rede: a lista publicada
# entra por ficheiro, que é a razão de o verificador aceitar esse argumento.
#
# Corre-se à mão com `sh .github/scripts/ci-labels-test.sh` a partir da raiz.
set -u

aqui=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
verificador="$aqui/ci-labels.sh"

passou=0
reprovou=0

ok() {
    passou=$((passou + 1))
    printf 'ok    %s\n' "$1"
}

falha() {
    reprovou=$((reprovou + 1))
    printf 'FALHA %s\n' "$1"
    shift
    for l in "$@"; do printf '        %s\n' "$l"; done
}

# Um workflow de fixture com os labels que se quiserem, na forma real.
workflow_com() {
    cat <<YAML
name: CI
on:
  pull_request:
jobs:
  rust:
    strategy:
      matrix:
        os: [$1]
    runs-on: \${{ matrix.os }}
    steps:
      - run: 'true'
  web:
    runs-on: $2
    steps:
      - run: 'true'
YAML
}

# Uma lista publicada com os labels dados, na forma do README (com backticks).
lista_com() {
    printf '# Available images\n\n'
    for l in "$@"; do printf '| Imagem | `%s` | sim |\n' "$l"; done
}

# verifica <descrição> <esperado> <conteúdo-do-workflow> <conteúdo-da-lista> [texto exigido]...
verifica() {
    descricao=$1
    esperado=$2
    wf=$3
    lista=$4
    shift 4

    raiz=$(mktemp -d)
    mkdir -p "$raiz/.github/scripts" "$raiz/.github/workflows"
    cp "$verificador" "$raiz/.github/scripts/ci-labels.sh"
    printf '%s\n' "$wf" > "$raiz/.github/workflows/ci.yml"
    printf '%s\n' "$lista" > "$raiz/lista.md"

    saida=$(sh "$raiz/.github/scripts/ci-labels.sh" "$raiz/lista.md" 2>&1)
    obtido=$?
    rm -rf "$raiz"

    problemas=''
    if [ "$obtido" != "$esperado" ]; then
        problemas="saiu $obtido, esperava $esperado"
    fi
    for exigido in "$@"; do
        case $saida in
            *"$exigido"*) ;;
            *) problemas="${problemas:+$problemas / }a saída não diz \"$exigido\"" ;;
        esac
    done

    if [ -z "$problemas" ]; then
        ok "$descricao"
    else
        falha "$descricao" "$problemas" "saída: $(printf '%s' "$saida" | tr '\n' '|')"
    fi
}

printf '%s\n' '--- a regra ---'

TODOS='`ubuntu-26.04` `macos-26` `macos-26-intel` `windows-2025` `ubuntu-24.04`'

verifica 'todos os fixados publicados aprova' 0 \
    "$(workflow_com 'ubuntu-26.04, macos-26, windows-latest' 'ubuntu-latest')" \
    "$(lista_com ubuntu-26.04 macos-26 macos-26-intel windows-2025 ubuntu-24.04)" \
    'ok        ubuntu-26.04' 'ok        macos-26' 'continuam publicados'

verifica 'um fixado retirado barra, e di-lo pelo nome' 1 \
    "$(workflow_com 'ubuntu-26.04, macos-99, windows-latest' 'ubuntu-latest')" \
    "$(lista_com ubuntu-26.04 macos-26 macos-26-intel windows-2025 ubuntu-24.04)" \
    'RETIRADO  macos-99' 'macos-99' 'fica em fila'

# O caso que prova que a comparação não é por substring. Sem os backticks,
# `macos-26` casaria dentro de `macos-26-intel` e um label retirado passava.
verifica 'macos-26 retirado NÃO passa por causa do macos-26-intel' 1 \
    "$(workflow_com 'macos-26, windows-latest' 'ubuntu-latest')" \
    "$(lista_com macos-26-intel ubuntu-26.04 windows-2025 ubuntu-24.04 macos-15)" \
    'RETIRADO  macos-26'

verifica 'o runs-on fixado de outro job também é vigiado' 1 \
    "$(workflow_com 'ubuntu-26.04, windows-latest' 'ubuntu-77.04')" \
    "$(lista_com ubuntu-26.04 macos-26 macos-26-intel windows-2025 ubuntu-24.04)" \
    'RETIRADO  ubuntu-77.04'

printf '%s\n' '--- o que FLUTUA não é vigiado ---'

verifica 'os -latest são descartados' 0 \
    "$(workflow_com 'ubuntu-26.04, windows-latest, macos-latest' 'ubuntu-latest')" \
    "$(lista_com ubuntu-26.04 macos-26 macos-26-intel windows-2025 ubuntu-24.04)" \
    'os 1 label'

printf '%s\n' '--- não conseguir medir NÃO é aprovar, e di-lo ---'

# Uma lista implausível não distingue «o nosso foi retirado» de «não consegui
# ler». As duas pedem coisas opostas a quem lê, por isso aqui avisa e deixa o
# run verde — uma rede intermitente não pode parar um PR — mas nomeia o que
# ficou sem verificação.
verifica 'uma lista implausível avisa em vez de concluir' 0 \
    "$(workflow_com 'ubuntu-26.04, macos-26, windows-latest' 'ubuntu-latest')" \
    "$(lista_com ubuntu-26.04 macos-26)" \
    '::warning::' 'nao verifiquei nada' 'SEM verificação' 'ubuntu-26.04'

verifica 'uma lista vazia avisa, e não barra' 0 \
    "$(workflow_com 'ubuntu-26.04, windows-latest' 'ubuntu-latest')" \
    '' \
    '::warning::' 'nao verifiquei nada'

printf '%s\n' '--- invocação ou extracção malformada: código 2 ---'

verifica 'um workflow sem labels fixados sai 2 e diz o que fazer' 2 \
    "$(workflow_com 'ubuntu-latest, windows-latest' 'ubuntu-latest')" \
    "$(lista_com ubuntu-26.04 macos-26 macos-26-intel windows-2025 ubuntu-24.04)" \
    'não encontrei nenhum label fixado' 'o extractor precisa'

raiz=$(mktemp -d)
mkdir -p "$raiz/.github/scripts" "$raiz/.github/workflows"
cp "$verificador" "$raiz/.github/scripts/ci-labels.sh"
workflow_com 'ubuntu-26.04, windows-latest' 'ubuntu-latest' > "$raiz/.github/workflows/ci.yml"
saida=$(sh "$raiz/.github/scripts/ci-labels.sh" "$raiz/nao-existe.md" 2>&1); obtido=$?
rm -rf "$raiz"
if [ "$obtido" = 2 ] && case $saida in *'não encontrei a lista'*) true ;; *) false ;; esac; then
    ok 'uma lista que não existe sai 2'
else
    falha 'uma lista que não existe sai 2' "saiu $obtido" "saída: $saida"
fi

printf '%s\n' '--- o verificador governa o workflow a sério ---'

estrutura() {
    case $3 in
        *"$2"*) ok "$1" ;;
        *) falha "$1" "não encontrei \"$2\"" ;;
    esac
}

wf="$aqui/../workflows/ci.yml"
if [ ! -f "$wf" ]; then
    falha 'o workflow existe' "não encontrei $wf"
else
    conteudo=$(cat "$wf")
    estrutura 'alguém corre este verificador no CI' 'ci-labels.sh' "$conteudo"
    # Um verificador fixado no label que desapareceu ficava na mesma fila que
    # está a tentar denunciar. O job dele corre num label que FLUTUA.
    bloco=$(awk '
        /^  labels:$/ { dentro = 1 }
        dentro && /^  [A-Za-z_][A-Za-z0-9_-]*:$/ && !/^  labels:$/ { exit }
        dentro
    ' "$wf")
    if [ -z "$bloco" ]; then
        falha 'encontrei o job labels no workflow' 'o extractor não achou um bloco `  labels:`'
    else
        ok 'encontrei o job labels no workflow'
        estrutura 'o job dele corre num label que flutua' 'runs-on: ubuntu-latest' "$bloco"
    fi
    # O extractor contra o workflow REAL, e não contra um de fixture: dá-se-lhe
    # uma lista plausível onde NENHUM dos nossos aparece, e ele tem de barrar e
    # nomear o que extraiu. Se o extractor deixasse de ver os labels reais —
    # porque alguém reformatou o `os:` ou o `runs-on:` —, isto ficava com
    # «não encontrei nenhum label fixado» (código 2) em vez de 1, e apanha-se.
    lista=$(mktemp)
    # Os nomes TÊM de parecer labels (prefixo + dígito), ou a lista não passa o
    # teste de plausibilidade e isto cai no caminho do aviso em vez do da
    # recusa. Foi o que a primeira versão deste caso fez, com `nada-1`.
    lista_com ubuntu-99.04 macos-99 macos-98-intel windows-9999 ubuntu-98.04 > "$lista"
    saida=$(sh "$verificador" "$lista" 2>&1); obtido=$?
    rm -f "$lista"
    if [ "$obtido" = 1 ] && case $saida in *RETIRADO*) true ;; *) false ;; esac; then
        ok "o extractor vê os labels do workflow real ($(printf '%s' "$saida" | grep -c RETIRADO) fixado(s))"
    else
        falha 'o extractor vê os labels do workflow real' \
            "saiu $obtido, esperava 1 com RETIRADO" "saída: $(printf '%s' "$saida" | tr '\n' '|')"
    fi
fi

printf '\n%s passaram, %s falharam\n' "$passou" "$reprovou"
[ "$reprovou" = 0 ]
