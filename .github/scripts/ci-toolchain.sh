#!/bin/sh
# A toolchain está FIXADA, os workflows concordam, e há uma stable mais nova?
#
# **Porque é que isto existe.** Medido a 2026-12-03: o job `desktop` ficou
# vermelho na primeira corrida a sério por quatro lints em código que o
# `tonic-build` gera, e o mesmo comando passava na máquina de quem o escreveu —
# `clippy 0.1.96` local contra `clippy 0.1.100` no runner, porque os jobs
# diziam `dtolnay/rust-toolchain@stable`. O `-D warnings` sobre uma toolchain
# que se move não é um portão: é o mesmo argumento que o `ci.yml` já tinha
# escrito para os labels dos runners — «um alvo que se move por baixo de um
# portão não é um portão» — e que nunca lhe tinha sido aplicado.
#
# Fixar compra o alvo estável e cria a obrigação que este ficheiro serve: um dia
# sai uma stable mais nova e alguém tem de decidir se faz o bump. Sem isto, a
# toolchain fixada envelhece em silêncio e a decisão nunca chega a ser tomada.
#
# **A versão NÃO se repete aqui.** Sai dos próprios workflows (as linhas
# `toolchain:`), por isso não há uma segunda lista para deixar de concordar com
# a primeira em silêncio — e o silêncio aqui significaria o portão a medir um
# compilador e o release a publicar com outro, que é a deriva mais cara que há
# (invisível até ao dia em que se corta uma versão).
#
# **Avisa, não barra.** Uma stable nova não é um defeito deste PR, e um check
# vermelho por uma razão que não é do PR ensina-se a ignorar. A única coisa que
# BARRA é a incoerência: dois workflows com versões diferentes, um workflow sem
# fixar, ou uma versão fixada que o canal não publica.
#
# Uso: `sh ci-toolchain.sh [ficheiro-com-o-channel-toml]`
# Sem argumento vai buscar o canal stable ao static.rust-lang.org. Com
# argumento, lê de um ficheiro — é assim que o teste o exercita sem rede.
#
# Saídas: 0 = coerente (com ou sem aviso de stable nova, ou sem conseguir medir
# o canal, e di-lo); 1 = incoerente, pelo nome; 2 = invocação ou extracção
# malformada.
set -u

CANAL='https://static.rust-lang.org/dist/channel-rust-stable.toml'

aqui=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
workflows="$aqui/../workflows"

if [ ! -d "$workflows" ]; then
    printf 'ci-toolchain: não encontrei %s\n' "$workflows" >&2
    exit 2
fi

# Todo o workflow que instale a toolchain tem de a fixar. O que se procura é o
# PAR: quem usa a acção, e com que versão.
sem_fixar=''
fixadas=''
for wf in "$workflows"/*.yml; do
    [ -f "$wf" ] || continue
    usa=$(grep -c 'dtolnay/rust-toolchain@' "$wf" 2>/dev/null || true)
    [ "${usa:-0}" -gt 0 ] || continue
    v=$(sed -n 's/^[[:space:]]*toolchain:[[:space:]]*\([0-9][0-9.]*\)[[:space:]]*$/\1/p' "$wf" | sort -u)
    n=$(printf '%s' "$v" | grep -c . || true)
    if [ "${n:-0}" = 0 ]; then
        sem_fixar="${sem_fixar:+$sem_fixar }$(basename "$wf")"
    else
        fixadas="${fixadas:+$fixadas }$v"
    fi
done

if [ -z "$fixadas" ] && [ -z "$sem_fixar" ]; then
    printf 'ci-toolchain: nenhum workflow instala a toolchain — se foi de propósito, tira este passo;\n' >&2
    printf 'ci-toolchain: se não, o extractor precisa de ser actualizado\n' >&2
    exit 2
fi

if [ -n "$sem_fixar" ]; then
    printf '::error::ci-toolchain: workflow(s) que instalam a toolchain e NAO a fixam: %s\n' "$sem_fixar"
    printf 'ci-toolchain: um deles mede com o compilador do dia e o outro com o fixado — a deriva entre\n' >&2
    printf 'ci-toolchain: workflows e invisivel ate ao dia em que se corta uma versao. Acrescenta\n' >&2
    printf 'ci-toolchain: `toolchain: <versao>` ao `with:` da accao.\n' >&2
    exit 1
fi

distintas=$(printf '%s' "$fixadas" | tr ' ' '\n' | sort -u)
quantas=$(printf '%s\n' "$distintas" | grep -c .)
if [ "$quantas" != 1 ]; then
    printf '::error::ci-toolchain: os workflows fixam versoes DIFERENTES: %s\n' "$(printf '%s' "$distintas" | tr '\n' ' ')"
    exit 1
fi
fixada=$distintas

# A stable publicada.
if [ $# -ge 1 ]; then
    if [ ! -f "$1" ]; then
        printf 'ci-toolchain: não encontrei o canal em %s\n' "$1" >&2
        exit 2
    fi
    canal=$(cat "$1")
else
    canal=$(curl -fsSL --max-time 30 "$CANAL" 2>/dev/null || true)
fi

publicada=$(printf '%s' "$canal" \
    | sed -n '/^\[pkg\.rust\]/,/^\[/ s/^version = "\([0-9][0-9.]*\).*/\1/p' | head -1)

if [ -z "$publicada" ]; then
    # Não se conseguiu medir. NÃO é um «passa»: é um aviso que o diz, e o run
    # fica verde porque uma rede intermitente não pode parar um PR.
    printf '::warning::ci-toolchain: nao verifiquei nada — nao consegui ler a versao stable do canal (rede? o formato mudou?)\n'
    printf 'ci-toolchain: a toolchain fixada que ficou SEM verificação: %s\n' "$fixada" >&2
    exit 0
fi

maior=$(printf '%s\n%s\n' "$fixada" "$publicada" | sort -V | tail -1)

if [ "$fixada" = "$publicada" ]; then
    printf 'ci-toolchain: a toolchain fixada (%s) é a stable publicada\n' "$fixada"
    exit 0
fi

if [ "$maior" = "$publicada" ]; then
    printf '::warning::ci-toolchain: ha uma stable mais nova — fixada %s, publicada %s. O bump e uma escolha, nao uma surpresa: ve o que o clippy novo passa a marcar antes de o fazer.\n' \
        "$fixada" "$publicada"
    exit 0
fi

printf '::error::ci-toolchain: a versao fixada (%s) e mais nova do que a stable publicada (%s)\n' "$fixada" "$publicada"
printf 'ci-toolchain: um runner nao instala uma versao que o canal nao tem — isto nao fica em fila, falha a instalar.\n' >&2
exit 1
