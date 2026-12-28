#!/usr/bin/env bash
# Checks spec/Cart.tla with TLC. Needs Java, and TLA2TOOLS set to the path of tla2tools.jar.
# The design must pass. Each weaker design must fail, which proves that the model can find the bug.
set -uo pipefail

spec=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/Cart.tla
: "${TLA2TOOLS:?Set TLA2TOOLS to the path of tla2tools.jar}"
work=$(mktemp -d "${TMPDIR:-/tmp}/treichel-tlc.XXXXXX")
trap 'rm -rf "$work"' EXIT
failures=0

run() { # NAME EXPECTED SKUS COMMANDS MAX_QTY WEB_MOVES USE_LOCK RAISE_BY_SKU CHECK_ALL
  local dir="$work/$1" actual
  mkdir "$dir"
  cat >"$dir/Cart.cfg" <<EOF
SPECIFICATION Spec
CONSTANTS
  Skus = $3
  Commands = $4
  MaxQty = $5
  Limit <- SameLimit
  WebMoves = $6
  UseLock = $7
  RaiseBySku = $8
  CheckAll = $9
INVARIANTS AddsAreSafe NoSilentHarm AloneIsSafe AddsAddUp
$(if [[ $2 == pass ]]; then echo 'PROPERTY AllFinish'; fi)
EOF
  java -XX:+UseParallelGC -cp "$TLA2TOOLS" tlc2.TLC -noGenerateSpecTE -workers auto -metadir "$dir/states" \
    -config "$dir/Cart.cfg" "$spec" >"$dir/out" 2>&1
  if grep -q 'No error has been found' "$dir/out"; then
    actual=pass
  else
    actual=$(sed -n 's/^Error: Invariant \(.*\) is violated.*/\1/p' "$dir/out" | head -1)
  fi
  if [[ $actual == "$2" ]]; then
    printf 'ok    %s: %s, %s\n' "$1" "$2" "$(grep -Eo '[0-9,]+ distinct states found' "$dir/out" | tail -1)"
  else
    printf 'FAIL  %s: expected %s, got %s\n' "$1" "$2" "${actual:-an error}"
    if [[ -n ${VERBOSE-} ]]; then cat "$dir/out"; else tail -40 "$dir/out"; fi
    failures=$((failures + 1))
  fi
}

run design-parallel        pass         '{"a","b"}'     '{"p","q"}' 2 1 TRUE  TRUE  TRUE
run design-website         pass         '{"a","b","c"}' '{"p"}'     2 1 TRUE  TRUE  TRUE
run no-lock                AddsAddUp    '{"a","b"}'     '{"p","q"}' 2 0 FALSE TRUE  TRUE
run raise-by-line          AddsAreSafe  '{"a","b","c"}' '{"p"}'     2 1 TRUE  FALSE TRUE
run check-own-sku-only     NoSilentHarm '{"a","b","c"}' '{"p"}'     2 1 TRUE  TRUE  FALSE
# Known limit: in the time of one request, the user removes the same product and adds another one.
run website-swaps-products NoSilentHarm '{"a","b","c"}' '{"p"}'     2 2 TRUE  TRUE  TRUE

exit "$((failures > 0))"
