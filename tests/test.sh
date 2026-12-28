#!/usr/bin/env bash
# Runs the CLI against a fake curl that behaves like the store's cart API. Uses no network and no token.
set -uo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/treichel-test.XXXXXX")
trap 'rm -rf "$work"' EXIT
export FAKE=$work XDG_CONFIG_HOME=$work/config PATH=$work/bin:$PATH
token=$(printf '0123456789abcdef%.0s' 1 2)
failures=0

mkdir "$work/bin"
cat >"$work/bin/curl" <<'EOF'
#!/usr/bin/env bash
# Keeps the larger quantity on add, caps a line at 300, and drops SKU 999, like the store.
printf '%s\n' "$*" >>"$FAKE/argv"
body=
while (($#)); do
  if [[ $1 == --data-raw ]]; then body=$2; fi
  shift
done
read -r _ _ url
url=${url//\"/}
printf '%s\n' "$url" >>"$FAKE/urls"
# Test hooks: "race" is a website change that arrives just before the next write.
# "lose" makes the store apply the next write without an answer.
if [[ -n $body && -e $FAKE/race ]]; then
  jq -c "$(cat "$FAKE/race")" "$FAKE/items" >"$FAKE/items.new" && mv "$FAKE/items.new" "$FAKE/items"
  rm "$FAKE/race"
fi
case $url in
  */items/update) filter='reduce $b.orderItems[] as $o (.; .[$o.index].quantity = ([$o.quantity, 300] | min)) | map(select(.quantity > 0))' ;;
  */items) filter='reduce ($b.orderItems[] | select(.id != "999")) as $o (.;
    if any(.[]; .id == $o.id) then map(if .id == $o.id then .quantity = ([.quantity, $o.quantity] | max) else . end)
    else . + [{id: $o.id, quantity: $o.quantity}] end) | map(.quantity = ([.quantity, 300] | min))' ;;
  *) filter=. ;;
esac
jq -c --argjson b "${body:-null}" "$filter" "$FAKE/items" >"$FAKE/items.new" && mv "$FAKE/items.new" "$FAKE/items"
if [[ -n $body && -e $FAKE/lose ]]; then rm "$FAKE/lose"; exit 28; fi
jq -c '{orderFormId: "secret-id", clientProfileData: {email: "person@example.com"}, shippingData: {address: {street: "Secret Street"}},
  items: map(. + {name: "Item \(.id)", sellingPrice: 250, availability: "available", measurementUnit: "un", unitMultiplier: 1}),
  totalizers: [{id: "Items", value: (map(.quantity * 250) | add // 0)}]}' "$FAKE/items"
EOF
chmod +x "$work/bin/curl"

run() { "${TEST_BASH:-bash}" "$root/bin/treichel" "$@"; }
cart() { jq -r 'map("\(.id):\(.quantity)") | join(" ")' "$work/items"; }
check() { # NAME EXPECTED ACTUAL
  if [[ $2 == "$3" ]]; then printf 'ok    %s\n' "$1"; else
    printf 'FAIL  %s\n      expected: %s\n      actual:   %s\n' "$1" "$2" "$3"
    failures=$((failures + 1))
  fi
}

content() { # Prints the package content that the SDK reads from a product name
  # shellcheck disable=SC2016
  "${TEST_BASH:-bash}" -c 'source "$1"; jq -nr --arg host "" --arg n "$2" "$_TREICHEL_PRODUCT_JQ \$n | content | if . then \"\(.[0] * 1000 | round / 1000) \(.[1])\" else \"-\" end"' _ "$root/lib/treichel.sh" "$1"
}
while IFS='|' read -r name expected; do
  check "content of '$name'" "$expected" "$(content "$name")"
done <<'EOF'
Café Torrado E Moído Tradicional Melitta 500g|0.5 kg
Lava Roupas Em Pó Brilhante Pacote 2,4kg|2.4 kg
Refrigerante Coca Cola Original Pet 2,5 Litros|2.5 l
Cerveja Amstel Lager 12x350ml|4.2 l
Café Solúvel Em Pó Lata Leve 200g Pague 190g|0.2 kg
Papel Higiênico Alphes 60 Metros Leve 12 Rolos Pague 11 Rolos|12 un
Papel Higiênico Familiar 30 Metros Leve 12 Pague 11 Rolos|12 un
Papel Higiênico Tenderly Folha Dupla 30m L12 P11|12 un
Aparelho Barbear Gillette Prestobarba Ultra3 Lv4 Pg3|4 un
Shampoo Clear Men Leve 400ml Pague 330ml|0.4 l
Limpador Uau Requinte Leve1l Pague 800ml|1 l
Fio Dental Condor Menta 50m Pague 25 Leve 50|-
Ovos De Galinha Granja Pelotense Brancos C/30|30 un
Guardanapo De Papel Bob 20x23cm C50|50 un
Café Cápsula Melitta 53g Contém 10 Unidades|-
Ventilador Cadence Vtr420 220v|-
EOF

tab=$'\t'
awk -F'|' -v OFS="$tab" '{print $1, $2, $3}' <<'EOF' | LC_ALL=C awk -v mode=index -f "$root/lib/search.awk" >"$work/words.tsv"
1|Café Torrado E Moído Tradicional Melitta 500g|Melitta Cafés
2|Chocolate Ao Leite Nestlé 90g|Nestlé Chocolates
3|Leite Uht Elegê Integral 1l|Elegê Leites
4|Shampoo Seda Ceramidas 325ml|Seda Shampoos
5|Refrigerante Coca Cola Original Pet 2,5 Litros|Coca Cola Refrigerantes
6|Papel Higiênico Mili Folha Dupla Com 12 Rolos|Mili Papel Higiênico
7|Água Mineral Fonte Ilha Com Gás 500ml|Fonte Ilha Águas
8|Água Mineral Fonte Ilha Sem Gás Pet 500ml|Fonte Ilha Águas
9|Pão De Forma Seven Boys 450g|Seven Boys Pães
10|Queijo Mussarela Fatiado Santa Clara 150g|Santa Clara Queijos
11|Molho De Tomate Fugini 300g|Fugini Molhos
12|Tomate Italiano Kg|Flv Tomate
13|Alimento Pedigree Para Cães Sabor Carne 900g|Pedigree Cães
14|Bergamota Ponkan Aprox. 1kg|Flv Frutas
EOF
while IFS='|' read -r query expected; do
  check "search for '$query'" "$expected" "$(LC_ALL=C TREICHEL_QUERY=$query awk -v mode=query -f "$root/lib/search.awk" "$work/words.tsv" |
    sort -t "$tab" -k2,2nr | awk '{print $1, $3; exit}')"
done <<'EOF'
cafe melita|1 1
CAFÉ MELLITA 500 g|1 1
leite|3 1
leite integral 1 litro|3 1
leite integral 1000ml|3 1
xampu|4 1
champu ceda|4 1
cocacola 2,5l|5 1
refri coca|5 1
papel igienico|6 1
papel hijienico duplo|6 1
agua sem gas|8 1
agua com gas|7 1
pães|9 1
quejo musarela|10 1
tomates|12 1
begramota|14 1
carne para churrasco|13 0
EOF
check 'search for nonsense finds nothing' '' "$(LC_ALL=C TREICHEL_QUERY='zzxxqq \n' awk -v mode=query -f "$root/lib/search.awk" "$work/words.tsv")"

printf '[{"id":"10","quantity":2}]' >"$work/items"

run cart >/dev/null 2>&1
check 'cart without a token fails' 1 $?
printf 'no token here' | run login >/dev/null 2>&1
check 'login rejects text without a token' 1 $?
run login "$token" >/dev/null 2>&1
check 'login rejects a token argument' 2 $?

output=$(printf "curl 'https://x' -b 'VtexIdclientAutCookie_a=LOGIN; checkout.vtex.com=__ofid=%s; b=c'" "$token" | run login 2>&1)
check 'login saves only the cart ID' "$token" "$(cat "$work/config/treichel/cart")"
check 'the token file is private' "$work/config/treichel/cart" "$(find "$work/config/treichel/cart" -perm 600)"
output+=$(run cart; run --json cart)
check 'output has no token or personal data' 0 "$(grep -cE "$token|secret-id|person@|Secret Street" <<<"$output")"

run add 10 20:3 >/dev/null
check 'add sums with the cart' '10:3 20:3' "$(cart)"
run add 20 20:2 >/dev/null
check 'add sums repeated SKUs' '10:3 20:6' "$(cart)"
run set 20:1 >/dev/null
check 'set replaces the quantity' '10:3 20:1' "$(cart)"
run set 10:0 30:4 >/dev/null
check 'set removes and adds in one call' '20:1 30:4' "$(cart)"
run remove 20 >/dev/null
check 'remove keeps the other items' '30:4' "$(cart)"

run remove 77 >/dev/null 2>&1
check 'remove fails for a SKU that is not in the cart' 1 $?
error=$(run add 999 40 2>&1 >/dev/null)
check 'add reports a SKU that the store drops' 'SKU 999: expected 1, the cart has 0' "$(tail -1 <<<"$error")"
run set 30:500 >/dev/null 2>&1
check 'set fails when the store lowers the quantity' 1 $?
before=$(cart)
for bad in 10:0 10:-1 10:1.5 10: abc '10 20' 10:1:2; do
  run add "$bad" >/dev/null 2>&1
  check "add rejects '$bad'" 1 $?
done
check 'rejected input does not change the cart' "$before" "$(cart)"

items() { printf '%s' "$1" >"$work/items"; }
three='[{"id":"1","quantity":1},{"id":"2","quantity":2},{"id":"3","quantity":3}]'

items "$three"
echo '.[1:]' >"$work/race"
error=$(run remove 2 2>&1 >/dev/null)
check 'remove reports a product that a website change made it hit' \
  'SKU 1: expected 1, the cart has 0 SKU 2: expected 0, the cart has 2 SKU 3: expected 3, the cart has 0' "$(tail -3 <<<"$error" | paste -sd' ' -)"
items "$three"
echo '.[1:]' >"$work/race"
run add 3 >/dev/null 2>&1
check 'add hits the right product during a website change' '0 2:2 3:4' "$? $(cart)"
items "$three"
touch "$work/lose"
run add 2:2 4 >/dev/null 2>&1
check 'add with a lost answer succeeds once' '0 1:1 2:4 3:3 4:1' "$? $(cart)"
items "$three"
for _ in 1 2 3 4 5 6; do run add 1 >/dev/null 2>&1 & done
wait
check 'parallel adds all count' '1:7 2:2 3:3' "$(cart)"

cp "$work/urls" "$work/urls.before"
for call in 'POST /transaction' 'POST /attachments/paymentData' 'POST /attachments/shippingData' 'DELETE /items' 'POST /items/../transaction'; do
  # shellcheck disable=SC2016,SC2086
  "${TEST_BASH:-bash}" -c 'source "$1"; _treichel_cart_request "$2" $3 "{}"' _ "$root/lib/treichel.sh" "$token" "$call" >/dev/null 2>&1
  check "the SDK refuses $call" 1 $?
done
check 'refused calls send nothing' "$(cat "$work/urls.before")" "$(cat "$work/urls")"
check 'the token is never a curl argument' 0 "$(grep -c "$token" "$work/argv")"

# shellcheck disable=SC2016
printf '#!/bin/sh\necho "$@" >"$FAKE/opened"\n' >"$work/bin/open"
chmod +x "$work/bin/open"
run open >/dev/null
check 'open shows the cart page without the token' 'https://delivery.atacadotreichel.com.br/checkout/#/cart' "$(cat "$work/opened")"

run logout
check 'logout deletes the token' no "$(if [[ -e $work/config/treichel/cart ]]; then echo yes; else echo no; fi)"

if ((failures)); then printf '%s failed\n' "$failures"; exit 1; fi
