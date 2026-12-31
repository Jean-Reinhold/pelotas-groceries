#!/usr/bin/env bash
# Checks the models with TLC. The design must pass. Each weaker design must break the rule in its line, which proves
# that the model can find that bug.
# Usage: spec/check.sh           (VERBOSE=1 prints all that TLC says about a failure)
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
# shellcheck source=spec/tools.sh
source tools.sh
work=$(mktemp -d "${TMPDIR:-/tmp}/groceries-tlc.XXXXXX")
trap 'rm -rf "$work"' EXIT
failures=0

check() { # NAME EXPECTED MODULE, and the configuration on the standard input
  local dir=$work/$1 actual states
  mkdir "$dir"
  cat >"$dir/$3.cfg"
  java -XX:+UseParallelGC -cp "$TLA2TOOLS" tlc2.TLC -workers auto -metadir "$dir/states" \
    -config "$dir/$3.cfg" "$3.tla" >"$dir/out" 2>&1 || true
  if grep -q 'No error has been found' "$dir/out"; then
    actual=pass
  else
    actual=$(sed -n 's/^Error: \(Invariant\|Action property\) \(.*\) is violated.*/\2/p;s/^Error: Invariant \(.*\) is violated.*/\1/p' "$dir/out" | head -1)
  fi
  states=$(grep -Eo '[0-9,]+ distinct states found' "$dir/out" | tail -1)
  if [[ $actual == "$2" ]]; then
    printf 'ok    %-26s %-16s %s\n' "$1" "$2" "$states"
  else
    printf 'FAIL  %s: expected %s, got %s\n' "$1" "$2" "${actual:-an error}"
    if [[ -n ${VERBOSE-} ]]; then cat "$dir/out"; else tail -40 "$dir/out"; fi
    failures=$((failures + 1))
  fi
}

workflow() { # NAME EXPECTED STORES RARE REMEMBERS LOOKS_FIRST RULES
  check "$1" "$2" Workflow <<CFG
SPECIFICATION Spec
CONSTANTS
  Stores = $3
  Rare = $4
  Remembers = $5
  LooksFirst = $6
$7
CFG
}

cart() { # NAME EXPECTED PRODUCTS RUNS MIN_QTY MAX_QTY WEB_MOVES USE_LOCK RAISE_BY_SKU CHECK_ALL
  check "$1" "$2" Cart <<CFG
SPECIFICATION Spec
CONSTANTS
  Products = $3
  Runs = $4
  MinQty = $5
  MaxQty = $6
  Limit <- SameLimit
  WebMoves = $7
  UseLock = $8
  RaiseBySku = $9
  CheckAll = ${10}
$(if [[ $2 == pass ]]; then
    echo 'INVARIANTS RaisesAreSafe NoSilentHarm AloneIsSafe'
    echo 'PROPERTY AllFinish'
  else
    echo "INVARIANT $2"
  fi)
CFG
}

all='INVARIANTS NeverTwice NoForgottenCart
PROPERTIES OnlyApproved ReadyIsTrue RunsEnd'
workflow workflow                pass            '{"A","B"}'     FALSE TRUE  TRUE  "$all"
workflow workflow-rare-events    pass            '{"A","B","C"}' TRUE  TRUE  TRUE  "$all"
workflow no-memory-pays-twice    NeverTwice      '{"A","B"}'     FALSE FALSE TRUE  'INVARIANT NeverTwice'
workflow no-memory-forgets-cart  NoForgottenCart '{"A","B"}'     FALSE FALSE TRUE  'INVARIANT NoForgottenCart'
workflow looks-at-one-cart-only  NeverTwice      '{"A","B"}'     FALSE TRUE  FALSE 'INVARIANT NeverTwice'

cart cart-two-runs          pass          '{"a","b"}'     '{"p","q"}' 0 2 1 TRUE  TRUE  TRUE
cart cart-website           pass          '{"a","b","c"}' '{"p"}'     1 2 2 TRUE  TRUE  TRUE
cart cart-take-out          pass          '{"a","b","c"}' '{"p"}'     0 2 1 TRUE  TRUE  TRUE
cart no-lock                NoSilentHarm  '{"a","b"}'     '{"p","q"}' 1 2 1 FALSE TRUE  TRUE
cart raise-by-line          RaisesAreSafe '{"a","b","c"}' '{"p"}'     1 2 1 TRUE  FALSE TRUE
cart check-own-product-only NoSilentHarm  '{"a","b","c"}' '{"p"}'     1 2 2 TRUE  TRUE  FALSE
# A known limit of the store. You take out the same product and add another one, both in the second between the read
# and the write. The number of the line then belongs to your new product.
cart two-moves-in-a-second  NoSilentHarm  '{"a","b","c"}' '{"p"}'     0 2 2 TRUE  TRUE  TRUE

exit "$((failures > 0))"
