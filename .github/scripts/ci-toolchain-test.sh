#!/bin/sh
# Teste do verificador da toolchain (`ci-toolchain.sh`).
#
# Corre a REGRA A SÉRIO — copia o ficheiro ao lado para árvores de fixture e
# invoca-o — e nunca uma cópia dela. Nenhum caso vai à rede: o canal stable
# entra por ficheiro, que é a razão de o verificador aceitar esse argumento.
#
# Corre-se à mão com `sh .github/scripts/ci-toolchain-test.sh` a partir da raiz.
set -u

aqui=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
verificador="$aqui/ci-toolchain.sh"
raiz_repo=$(CDPATH= cd -- "$aqui/../.." && pwd)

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

# Um workflow de fixture que instala a toolchain, fixada na versão dada (ou
# sem fixar, se não se der nenhuma) — na forma real.
workflow_com() {
    printf 'name: X\non:\n  pull_request:\njobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n'
    printf '      - uses: dtolnay/rust-toolchain@stable\n        with:\n'
    if [ $# -ge 1 ] && [ -n "$1" ]; then
        printf '          toolchain: %s\n' "$1"
    fi
    printf '          components: clippy\n'
}

# Um canal stable de fixture, na forma do TOML a sério.
canal_com() {
    printf '[pkg.cargo]\nversion = "1.0.0 (deadbeef 2020-01-01)"\n\n'
    printf '[pkg.rust]\nversion = "%s (20ddd0171 2026-11-25)"\ngit_commit_hash = "20ddd01716"\n' "$1"
}

# verifica <descrição> <esperado> <canal> <wf-ci> [wf-release] [texto exigido]...
# Um `-` em <wf-release> diz «não crias esse ficheiro».
verifica() {
    descricao=$1
    esperado=$2
    canal=$3
    wf_ci=$4
    wf_rel=$5
    shift 5

    raiz=$(mktemp -d)
    mkdir -p "$raiz/.github/scripts" "$raiz/.github/workflows"
    cp "$verificador" "$raiz/.github/scripts/ci-toolchain.sh"
    printf '%s' "$wf_ci" > "$raiz/.github/workflows/ci.yml"
    if [ "$wf_rel" != '-' ]; then
        printf '%s' "$wf_rel" > "$raiz/.github/workflows/release.yml"
    fi
    printf '%s' "$canal" > "$raiz/canal.toml"

    saida=$(sh "$raiz/.github/scripts/ci-toolchain.sh" "$raiz/canal.toml" 2>&1)
    obtido=$?
    rm -rf "$raiz"

    problemas=''
    if [ "$obtido" != "$esperado" ]; then
        problemas="saiu $obtido, esperava $esperado"
    fi
    for exigido in "$@"; do
        case $saida in
            *"$exigido"*) ;;
            *) problemas="${problemas:+$problemas; }não disse '$exigido'" ;;
        esac
    done

    if [ -z "$problemas" ]; then
        ok "$descricao"
    else
        falha "$descricao" "$problemas" "saída: $(printf '%s' "$saida" | tr '\n' '|')"
    fi
}

printf '%s\n' '--- coerente ---'
verifica 'fixada igual à publicada passa, e di-lo' 0 \
    "$(canal_com 1.100.1)" "$(workflow_com 1.100.1)" "$(workflow_com 1.100.1)" \
    'é a stable publicada' '1.100.1'

printf '\n%s\n' '--- a obrigação que fixar compra: avisa, não barra ---'
verifica 'uma stable mais nova AVISA e sai 0' 0 \
    "$(canal_com 1.101.0)" "$(workflow_com 1.100.1)" "$(workflow_com 1.100.1)" \
    '::warning::' 'fixada 1.100.1' 'publicada 1.101.0'

printf '\n%s\n' '--- o que BARRA é a incoerência ---'
verifica 'dois workflows com versões diferentes barram, e nomeia as duas' 1 \
    "$(canal_com 1.100.1)" "$(workflow_com 1.100.1)" "$(workflow_com 1.99.0)" \
    '::error::' '1.100.1' '1.99.0'
verifica 'um workflow que instala e não fixa barra, pelo nome do ficheiro' 1 \
    "$(canal_com 1.100.1)" "$(workflow_com 1.100.1)" "$(workflow_com '')" \
    '::error::' 'release.yml'
verifica 'uma versão fixada que o canal não publica barra' 1 \
    "$(canal_com 1.99.0)" "$(workflow_com 1.100.1)" "$(workflow_com 1.100.1)" \
    '::error::' 'mais nova do que a stable publicada'

printf '\n%s\n' '--- não conseguir medir NÃO é aprovar, e di-lo ---'
verifica 'um canal ilegível avisa em vez de concluir' 0 \
    'lixo que não é um channel toml' "$(workflow_com 1.100.1)" "$(workflow_com 1.100.1)" \
    '::warning::' 'nao verifiquei nada'

printf '\n%s\n' '--- invocação ou extracção malformada: código 2 ---'
verifica 'nenhum workflow a instalar a toolchain sai 2 e diz o que fazer' 2 \
    "$(canal_com 1.100.1)" 'name: X
on:
  pull_request:
jobs:
  j:
    runs-on: ubuntu-latest
    steps:
      - run: "true"
' '-' \
    'extractor precisa de ser actualizado'

raiz=$(mktemp -d)
mkdir -p "$raiz/.github/scripts" "$raiz/.github/workflows"
cp "$verificador" "$raiz/.github/scripts/ci-toolchain.sh"
workflow_com 1.100.1 > "$raiz/.github/workflows/ci.yml"
saida=$(sh "$raiz/.github/scripts/ci-toolchain.sh" "$raiz/nao-existe.toml" 2>&1); obtido=$?
rm -rf "$raiz"
if [ "$obtido" = 2 ]; then ok 'um canal que não existe sai 2'
else falha 'um canal que não existe sai 2' "saiu $obtido, esperava 2"; fi

printf '\n%s\n' '--- o verificador governa os workflows a sério ---'
# Alguém corre isto no CI? Uma regra que ninguém chama não é um portão.
if grep -q 'ci-toolchain.sh' "$raiz_repo/.github/workflows/ci.yml" 2>/dev/null; then
    ok 'alguém corre este verificador no CI'
else
    falha 'alguém corre este verificador no CI' \
        'nenhum passo do ci.yml chama ci-toolchain.sh'
fi

# E o extractor lê os workflows REAIS? Prova-se sem ser tautológico: dá-se-lhe
# um canal deliberadamente ANTIGO e exige-se que ele recuse por a fixada ser
# mais nova. Isso só acontece se ele tiver lido uma versão de verdade.
canal=$(mktemp)
canal_com 1.0.0 > "$canal"
saida=$(sh "$verificador" "$canal" 2>&1); obtido=$?
rm -f "$canal"
if [ "$obtido" = 1 ] && case $saida in *'mais nova do que a stable publicada'*) true ;; *) false ;; esac; then
    ok "o extractor lê os workflows reais, e estão fixados e de acordo"
else
    falha 'o extractor lê os workflows reais, e estão fixados e de acordo' \
        "saiu $obtido, esperava 1" "saída: $(printf '%s' "$saida" | tr '\n' '|')"
fi

# E a comparação funciona no outro sentido, contra a fixação real.
canal=$(mktemp)
canal_com 9.9.9 > "$canal"
saida=$(sh "$verificador" "$canal" 2>&1); obtido=$?
rm -f "$canal"
if [ "$obtido" = 0 ] && case $saida in *'::warning::'*) true ;; *) false ;; esac; then
    ok 'contra uma stable muito mais nova, avisa sem barrar'
else
    falha 'contra uma stable muito mais nova, avisa sem barrar' \
        "saiu $obtido, esperava 0 com ::warning::" "saída: $(printf '%s' "$saida" | tr '\n' '|')"
fi

printf '\n%s passaram, %s falharam\n' "$passou" "$reprovou"
[ "$reprovou" = 0 ]
