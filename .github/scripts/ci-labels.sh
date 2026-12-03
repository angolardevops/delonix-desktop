#!/bin/sh
# Os labels de runner FIXADOS neste workflow ainda existem?
#
# **Porque é que isto existe.** Fixar um label compra uma coisa — um alvo que
# não se move por baixo de um portão — e cria uma obrigação: um dia a imagem é
# retirada. E o sintoma disso é o PIOR possível para diagnosticar, porque é
# igual a outro que este repositório já mediu: o job fica em FILA e morre aos
# ~15 minutos com zero passos, exactamente como quando falta capacidade de
# macOS arm64 (4 de 8 tentativas, nas palavras do GitHub). Sem este passo, a
# pessoa que apanhasse isso procuraria escassez durante uma tarde.
#
# **A lista dos fixados NÃO se repete aqui.** Sai do próprio `ci.yml` — do
# `os: [...]` da matriz e dos `runs-on:` —, descartando o que termina em
# `-latest` (esses flutuam de propósito) e o que é uma expressão `${{ … }}`.
# Uma segunda lista escrita à mão é como as duas deixam de concordar em
# silêncio, e o silêncio aqui significa um label fixado que ninguém vigia.
#
# **Corre num label que FLUTUA, e isso é de desenho.** Um verificador fixado no
# label que desapareceu ficaria na mesma fila que está a tentar denunciar.
#
# Uso: `sh ci-labels.sh [ficheiro-com-a-lista-publicada]`
# Sem argumento vai buscar o README do `actions/runner-images`, que é onde os
# labels disponíveis estão nomeados. Com argumento, lê de um ficheiro — é assim
# que o teste o exercita sem rede.
#
# Saídas: 0 = todos existem (ou não se conseguiu medir, e di-lo); 1 = um fixado
# já não é publicado, pelo nome; 2 = invocação ou extracção malformada.
set -u

FONTE='https://raw.githubusercontent.com/actions/runner-images/main/README.md'

# Abaixo deste número de labels a lista não é plausível, e aí não se pode
# concluir «o nosso foi retirado» — só «não consegui ler». Os dois pedem coisas
# opostas a quem lê, por isso não podem sair com o mesmo código.
MINIMO_PLAUSIVEL=5

aqui=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
workflow="$aqui/../workflows/ci.yml"

if [ ! -f "$workflow" ]; then
    printf 'ci-labels: não encontrei %s\n' "$workflow" >&2
    exit 2
fi

# Os labels fixados, tirados do workflow.
fixados=$(awk '
    /^[[:space:]]*os:[[:space:]]*\[/ {
        linha = $0
        sub(/^[^[]*\[/, "", linha)
        sub(/\].*$/, "", linha)
        n = split(linha, partes, ",")
        for (i = 1; i <= n; i++) {
            gsub(/^[[:space:]]+|[[:space:]]+$/, "", partes[i])
            if (partes[i] != "") print partes[i]
        }
    }
    /^[[:space:]]*runs-on:[[:space:]]*[^$[:space:]]/ {
        linha = $0
        sub(/^[[:space:]]*runs-on:[[:space:]]*/, "", linha)
        gsub(/[[:space:]]+$/, "", linha)
        if (linha != "") print linha
    }
' "$workflow" | grep -v -- '-latest$' | sort -u)

if [ -z "$fixados" ]; then
    printf 'ci-labels: não encontrei nenhum label fixado em %s\n' "$workflow" >&2
    printf 'ci-labels: se os tiraste todos, tira também este passo; se não, o extractor precisa de ser actualizado\n' >&2
    exit 2
fi

# A lista publicada.
if [ $# -ge 1 ]; then
    if [ ! -f "$1" ]; then
        printf 'ci-labels: não encontrei a lista em %s\n' "$1" >&2
        exit 2
    fi
    publicada=$(cat "$1")
else
    publicada=$(curl -fsSL --max-time 30 "$FONTE" 2>/dev/null || true)
fi

quantos=$(printf '%s' "$publicada" \
    | grep -oE '`(ubuntu|windows|macos)-[0-9][A-Za-z0-9.-]*`' | sort -u | wc -l | tr -d ' ')

if [ "${quantos:-0}" -lt "$MINIMO_PLAUSIVEL" ]; then
    # Não se conseguiu medir. Isto NÃO é um «passa»: é um aviso que o diz, e o
    # run fica verde porque uma rede intermitente não pode parar um PR.
    printf '::warning::ci-labels: nao verifiquei nada — a lista publicada veio com %s label(s), menos do que os %s minimos (rede? o README mudou de forma?)\n' \
        "${quantos:-0}" "$MINIMO_PLAUSIVEL"
    printf 'ci-labels: labels fixados que ficaram SEM verificação:\n' >&2
    printf '%s\n' "$fixados" | sed 's/^/  /' >&2
    exit 0
fi

# A comparação é com os backticks, e não por substring: sem eles, `macos-26`
# casaria dentro de `macos-26-intel` e um label retirado passaria por existir.
faltam=''
for label in $fixados; do
    if printf '%s' "$publicada" | grep -qF "\`$label\`"; then
        printf '  ok        %s\n' "$label"
    else
        printf '  RETIRADO  %s\n' "$label"
        faltam="${faltam:+$faltam }$label"
    fi
done

if [ -n "$faltam" ]; then
    printf '::error::ci-labels: label(s) fixado(s) que a lista publicada ja nao nomeia: %s\n' "$faltam"
    printf 'ci-labels: um job fixado num label retirado NAO falha — fica em fila e morre aos ~15 minutos com zero passos,\n' >&2
    printf 'ci-labels: que e o mesmo sintoma da falta de capacidade de macOS arm64. Faz o bump em .github/workflows/ci.yml.\n' >&2
    printf 'ci-labels: a lista publicada esta em %s\n' "$FONTE" >&2
    exit 1
fi

printf 'ci-labels: os %s label(s) fixado(s) continuam publicados\n' "$(printf '%s\n' "$fixados" | wc -l | tr -d ' ')"
