#!/bin/sh
# O PORTÃO do CI: só aprova se TODAS as pernas tiverem passado.
#
# Quem são "todas as pernas" não está escrito aqui: vem do contexto `needs` do
# job, entregue em JSON na variável de ambiente NEEDS (`${{ toJSON(needs) }}`).
# É de propósito. Uma segunda lista de pernas, escrita à mão ao lado do
# `needs:`, é como as duas deixam de concordar em silêncio — e o silêncio aqui
# significa um portão que deixou de olhar para uma perna sem ninguém notar.
#
# A regra é uma LISTA DE PERMITIDOS (`= success`), nunca uma lista de falhas
# conhecidas. Medido em 2026-12-02 no PR #10, não deduzido: com um job de macOS
# arm64 que nunca recebeu runner, `needs.rust.result` voltou **`abandoned`** —
# um valor que não está na documentação dos resultados possíveis e que não
# estava em nenhuma das combinações com que o portão foi provado quando nasceu.
# Escrito ao contrário («barra failure, cancelled e skipped»), `abandoned`
# passava como verde e o PR teria sido aprovado com o macOS não-medido.
#
# Invoca-se com `sh <ficheiro>`: o bit de execução está posto, mas não é
# carregado — assim um ficheiro copiado ou extraído sem ele continua a correr.
set -u

if ! command -v jq >/dev/null 2>&1; then
    printf 'ci-gate: o jq não está no PATH, e é ele que lê as pernas\n' >&2
    exit 2
fi

# NÃO se usa `${NEEDS:?...}` aqui: o código com que essa expansão mata a shell
# é 1 no bash e 2 no dash, e o CI corre dash enquanto a máquina de quem
# escreveu isto corre bash — o mesmo caso daria códigos diferentes nos dois
# sítios, e um teste que afirma um deles seria vermelho no outro.
if [ -z "${NEEDS:-}" ]; then
    printf 'ci-gate: a variável NEEDS está vazia ou não definida — esperava o toJSON(needs) do job\n' >&2
    exit 2
fi

# O `toJSON(needs)` dá um objecto `{"<job>": {"result": "...", "outputs": {}}}`.
# Qualquer outra forma é um erro de invocação, não uma perna que falhou — e as
# duas mandam o leitor para sítios opostos, por isso saem com códigos
# diferentes (2 contra 1) e esta imprime o valor em cru.
if ! printf '%s' "$NEEDS" | jq -e 'type == "object"' >/dev/null 2>&1; then
    printf 'ci-gate: NEEDS não é um objecto JSON — esperava o toJSON(needs) do job\n' >&2
    printf 'ci-gate: NEEDS = %s\n' "$NEEDS" >&2
    exit 2
fi

# O `?` depois de `.result` suprime o erro de uma perna com outra forma: fica
# vazia, e uma perna vazia é tratada em baixo como invocação malformada.
pernas=$(printf '%s' "$NEEDS" | jq -r 'to_entries[] | "\(.key)=\(.value.result? // "")"')

if [ -z "$pernas" ]; then
    printf 'ci-gate: nenhuma perna em NEEDS — não há nada medido para aprovar\n' >&2
    exit 2
fi

OLDIFS=$IFS
IFS='
'

largura=0
for perna in $pernas; do
    nome=${perna%%=*}
    if [ "${#nome}" -gt "$largura" ]; then largura=${#nome}; fi
done

# Imprime TODAS as pernas antes de decidir, e não só a que falhou: um portão
# que só diz "falhou" manda procurar. Nesta sessão o `grep` com que fui ler
# este log escondeu-me a linha que importava três vezes.
falhou=0
malformado=0
for perna in $pernas; do
    nome=${perna%%=*}
    resultado=${perna#*=}
    printf "%-${largura}s  %s\n" "$nome" "$resultado"
    if [ -z "$resultado" ]; then
        printf 'ci-gate: a perna "%s" não trouxe resultado\n' "$nome" >&2
        malformado=1
    elif [ "$resultado" != success ]; then
        falhou=1
    fi
done

IFS=$OLDIFS

if [ "$malformado" = 1 ]; then
    printf 'ci-gate: NEEDS = %s\n' "$NEEDS" >&2
    exit 2
fi

exit $falhou
