#!/bin/sh
# Teste do portão do CI (`ci-gate.sh`).
#
# Corre a REGRA A SÉRIO — invoca o ficheiro ao lado — e não uma cópia dela.
# Uma cópia da regra dentro do teste é duas regras, e no dia em que uma mudar
# o teste continua verde a provar a outra.
#
# Porque é que isto está no repositório: as combinações com que o portão foi
# provado quando nasceu foram uma shell local, que ninguém volta a correr, e o
# valor que realmente aconteceu depois (`abandoned`, PR #10) não estava nelas.
#
# Corre-se à mão com `sh .github/scripts/ci-gate-test.sh` a partir da raiz.
set -u

aqui=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
portao="$aqui/ci-gate.sh"
raiz=$(CDPATH= cd -- "$aqui/../.." && pwd)
workflow="$raiz/.github/workflows/ci.yml"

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
    for linha in "$@"; do printf '        %s\n' "$linha"; done
}

# Monta o JSON com a forma que o `toJSON(needs)` produz.
needs_json() {
    separador=''
    printf '{'
    for par in "$@"; do
        printf '%s"%s": {"result": "%s", "outputs": {}}' \
            "$separador" "${par%%=*}" "${par#*=}"
        separador=', '
    done
    printf '}'
}

# verifica <descrição> <código esperado> <NEEDS> [texto que a saída tem de dizer]...
verifica() {
    descricao=$1
    esperado=$2
    needs=$3
    shift 3

    saida=$(NEEDS="$needs" sh "$portao" 2>&1)
    obtido=$?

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

# O caso que aprova. É o único.
verifica 'tudo success aprova' 0 \
    "$(needs_json rust=success web=success)" \
    'rust' 'web' 'success'

# Os valores documentados que não são success.
verifica 'failure barra' 1 "$(needs_json rust=success web=failure)" 'web' 'failure'
verifica 'cancelled barra' 1 "$(needs_json rust=cancelled web=success)" 'rust' 'cancelled'
verifica 'skipped barra' 1 "$(needs_json rust=skipped web=success)" 'rust' 'skipped'

# O VALOR QUE ACONTECEU: medido no PR #10 quando o macOS arm64 nunca recebeu
# runner. Não está na documentação dos resultados possíveis, e é a razão de a
# regra ser uma lista de permitidos. Este é o caso mais importante do ficheiro.
verifica 'abandoned barra, e é dito na saída' 1 \
    "$(needs_json rust=abandoned web=success)" \
    'rust' 'abandoned'

# E o próximo valor que o GitHub inventar, que por definição ainda não
# conhecemos. Se este caso ficar verde, a regra virou lista de proibidos.
verifica 'um valor novo e desconhecido barra' 1 \
    "$(needs_json rust=um-resultado-que-ainda-nao-existe web=success)" \
    'rust' 'um-resultado-que-ainda-nao-existe'

# Comparação exacta: nem maiúsculas nem espaços passam por success.
verifica 'Success com maiúscula barra' 1 "$(needs_json rust=Success web=success)" 'rust'
verifica 'success com espaço à frente barra' 1 "$(needs_json 'rust= success' web=success)" 'rust'

# Não pára na primeira perna: a que falha pode ser qualquer uma, e todas são
# impressas. Foi um `for` a reatribuir variáveis que estragou a primeira versão
# deste teste, por isso as duas ordens estão aqui.
verifica 'a primeira perna a falhar barra' 1 "$(needs_json rust=failure web=success)" 'rust' 'web'
verifica 'a última perna a falhar barra' 1 "$(needs_json rust=success web=failure)" 'rust' 'web'
verifica 'três pernas, a do meio falha' 1 \
    "$(needs_json rust=success web=failure gate_test=success)" \
    'rust' 'web' 'gate_test'

# A forma REAL, copiada do log do run 47065450008 (2026-12-03). Os casos de cima
# constroem JSON compacto; o `toJSON(needs)` entrega-o indentado e em VÁRIAS
# LINHAS, que é a forma que o código de produção recebe de facto — e um teste
# que só usa a outra prova o algoritmo e não a entrada.
#
# Isto é uma amostra do que foi medido naquele dia, não um contrato: se o
# GitHub mudar a forma, este caso continua verde e é o portão que apanha a
# mudança, falhando FECHADO (perna sem resultado -> código 2, com o valor em
# cru no log).
real=$(cat <<'JSON'
{
  "rust": {
    "result": "success",
    "outputs": {}
  },
  "web": {
    "result": "success",
    "outputs": {}
  },
  "gate_test": {
    "result": "success",
    "outputs": {}
  }
}
JSON
)
verifica 'a forma real do toJSON(needs), indentada e em várias linhas' 0 \
    "$real" 'rust' 'web' 'gate_test' 'success'

# E a mesma forma com uma perna morta à fome, que é o caso do #10.
verifica 'a forma real com UMA perna abandoned, como no #10' 1 \
    "$(printf '%s' "$real" | awk '!trocado && sub(/"result": "success"/, "\"result\": \"abandoned\"") { trocado = 1 } { print }')" \
    'rust' 'abandoned' 'web' 'success'

printf '%s\n' '--- invocação malformada: código 2, distinto de uma perna que falhou ---'

verifica 'NEEDS vazio' 2 '' 'NEEDS'
verifica 'nenhuma perna' 2 '{}' 'nada medido'
verifica 'JSON inválido' 2 '{isto não é json' 'NEEDS'
verifica 'JSON que não é objecto' 2 '[1, 2]' 'NEEDS'
verifica 'perna sem resultado' 2 '{"rust": {"outputs": {}}}' 'rust'
verifica 'perna com outra forma' 2 '{"rust": "success"}' 'rust'

printf '%s\n' '--- o portão governa o workflow (uma regra que ninguém chama não é um portão) ---'

estrutura() {
    descricao=$1
    agulha=$2
    onde=$3
    case $onde in
        *"$agulha"*) ok "$descricao" ;;
        *) falha "$descricao" "não encontrei \"$agulha\"" ;;
    esac
}

if [ ! -f "$workflow" ]; then
    falha 'o workflow existe' "não encontrei $workflow"
else
    bloco=$(awk '
        /^  gate:$/ { dentro = 1 }
        dentro && /^  [A-Za-z_][A-Za-z0-9_-]*:$/ && !/^  gate:$/ { exit }
        dentro
    ' "$workflow")

    if [ -z "$bloco" ]; then
        falha 'encontrei o job gate no workflow' \
            'o extractor não achou um bloco `  gate:` — se o reformataste, actualiza este teste'
    else
        ok 'encontrei o job gate no workflow'
        # Sem `if: always()` o portão fica SKIPPED quando uma perna falha, e o
        # GitHub conta um check exigido skipped como satisfeito. É a linha que
        # faz o portão valer algo, e por isso está afixada aqui.
        estrutura 'o portão corre mesmo com uma perna falhada (if: always())' 'if: always()' "$bloco"
        estrutura 'o portão chama esta regra' 'ci-gate.sh' "$bloco"
        estrutura 'as pernas vêm do needs, sem segunda lista' 'toJSON(needs)' "$bloco"

        # Todo o job que não seja o portão tem de estar no `needs:` dele.
        # Sem isto, acrescentar um job ao CI deixa-o fora do portão em silêncio
        # — e um job fora do portão é um job que pode falhar sem barrar nada.
        linha_needs=$(printf '%s\n' "$bloco" | sed -n 's/^ *needs: *//p')
        ids=$(awk '
            /^jobs:$/ { dentro = 1; next }
            dentro && /^  [A-Za-z_][A-Za-z0-9_-]*:$/ { sub(/:$/, ""); sub(/^  /, ""); print }
        ' "$workflow")
        if [ -z "$linha_needs" ] || [ -z "$ids" ]; then
            falha 'li o needs do portão e a lista de jobs' \
                "needs=\"$linha_needs\" jobs=\"$(printf '%s' "$ids" | tr '\n' ' ')\""
        else
            fora=''
            for id in $ids; do
                [ "$id" = gate ] && continue
                case $linha_needs in
                    *"$id"*) ;;
                    *) fora="${fora:+$fora }$id" ;;
                esac
            done
            if [ -z "$fora" ]; then
                ok "todos os jobs estão no needs do portão ($(printf '%s' "$ids" | tr '\n' ' '))"
            else
                falha 'todos os jobs estão no needs do portão' "fora do portão: $fora"
            fi
        fi
    fi

    estrutura 'alguém corre este teste no CI' 'ci-gate-test.sh' "$(cat "$workflow")"
fi

echo
printf '%s passaram, %s falharam\n' "$passou" "$reprovou"
[ "$reprovou" = 0 ]
