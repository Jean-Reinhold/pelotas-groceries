#!/usr/bin/env bash
# Runs real commands against the real store and checks the recording against the TLA+ model.
# Uses a new anonymous cart, never your own. Needs Java, and TLA2TOOLS set to the path of tla2tools.jar.
# Usage: spec/live.sh [COMMANDS] [SEED]
set -uo pipefail

spec=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
: "${TLA2TOOLS:?Set TLA2TOOLS to the path of tla2tools.jar}"
count=${1:-30}
RANDOM=${2:-$$}
work=$(mktemp -d "${TMPDIR:-/tmp}/treichel-live.XXXXXX")
trap 'rm -rf "$work"' EXIT
export XDG_CONFIG_HOME=$work/config LIVE=$work
LIVE_CURL=$(command -v curl)
export LIVE_CURL
# shellcheck source-path=SCRIPTDIR source=../lib/treichel.sh
source "$spec/../lib/treichel.sh"
skus=(4442 6143 3141)

cat >"$work/website.sh" <<'EOF'
# One call to the store, as the website makes it. Records the cart before and after.
cart() { treichel_cart | jq -c '[.items[] | {sku, qty: .quantity}]'; }
website() { # post SKU QUANTITY | update LINE QUANTITY
  local before body action
  before=$(cart) || return 1
  if [[ $1 == post ]]; then
    action=/items body="{\"orderItems\":[{\"id\":\"$2\",\"quantity\":$3,\"seller\":\"1\"}]}"
  else
    action=/items/update body="{\"orderItems\":[{\"index\":$(($2 - 1)),\"quantity\":$3}]}"
  fi
  _treichel_cart_request "$(_treichel_cart_id)" POST "$action" "$body" >/dev/null 2>&1
  jq -cn --arg call "$1" --arg target "$2" --argjson n "$3" --argjson before "$before" --argjson after "$(cart)" \
    '{call: $call, sku: (if $call == "post" then $target else "" end), line: (if $call == "post" then 0 else ($target | tonumber) end),
      n: $n, before: $before, after: $after}' >>"$LIVE/requests"
}
EOF
# shellcheck source=/dev/null
source "$work/website.sh"

# This curl makes a website change just before a write, and can throw the answer away.
mkdir "$work/bin"
cat >"$work/bin/curl" <<EOF
#!/usr/bin/env bash
if [[ " \$* " != *" --data-raw "* ]]; then exec "\$LIVE_CURL" "\$@"; fi
config=\$(cat)
(
  PATH=\${PATH#*:}
  source "$spec/../lib/treichel.sh"
  source "\$LIVE/website.sh"
  if [[ -s \$LIVE/race ]]; then read -r call target n <"\$LIVE/race"; website "\$call" "\$target" "\$n"; fi
  cart >"\$LIVE/now"
)
if [[ -e \$LIVE/lose ]]; then "\$LIVE_CURL" "\$@" <<<"\$config" >/dev/null; exit 28; fi
"\$LIVE_CURL" "\$@" <<<"\$config"
EOF
chmod +x "$work/bin/curl"

other=
pick() { eval "$1=\${skus[RANDOM % ${#skus[@]}]}"; }
_treichel_http GET /api/checkout/pub/orderForm | jq -r .orderFormId | treichel_login >/dev/null || exit 1
touch "$work/requests" "$work/runs" "$work/parallel"

printf 'Sending requests of the website\n'
_treichel_cart_request "$(_treichel_cart_id)" POST /items '{"orderItems":[{"id":"4442","quantity":999,"seller":"1"},{"id":"6143","quantity":999,"seller":"1"},{"id":"3141","quantity":999,"seller":"1"}]}' |
  jq -c '.items | map({(.sku): .quantity}) | add' >"$work/limits" || exit 1
for _ in 1 2 3; do website update 1 0; done
for args in 'post 4442 2' 'post 6143 3' 'post 4442 1' 'post 4442 5' 'update 1 2' 'post 3141 999' 'update 2 0' 'update 9 1' 'update 2 999' 'update 1 0'; do
  # shellcheck disable=SC2086
  website $args || exit 1
done

printf 'Running %s commands, some with website changes and lost answers\n' "$count"
for ((i = 0; i < count; i++)); do
  # Keep enough lines in the cart for a change to move them.
  if (($(cart | jq length) < 2)); then for sku in "${skus[@]}"; do website post "$sku" $((RANDOM % 3 + 1)); done; fi
  seen=$(cart)
  lines=$(jq length <<<"$seen")
  pick sku
  if ((RANDOM % 3 == 0)); then
    kind=add n=$((RANDOM % 3 + 1)) command=(treichel_add "$sku:$n")
  else
    kind='set' n=$((RANDOM % 4)) command=(treichel_set "$sku:$n")
  fi
  : >"$work/race"
  case $((RANDOM % 4)) in
    0) printf 'update %s 0\n' $((RANDOM % lines + 1)) >"$work/race" ;;
    1) printf 'update %s %s\n' $((RANDOM % lines + 1)) $((RANDOM % 4 + 1)) >"$work/race" ;;
    2) pick other; printf 'post %s %s\n' "$other" $((RANDOM % 5 + 1)) >"$work/race" ;;
  esac
  rm -f "$work/lose" "$work/now"
  lost=false
  if ((RANDOM % 4 == 0)); then touch "$work/lose"; lost=true; fi
  if (PATH=$work/bin:$PATH; "${command[@]}") >/dev/null 2>&1; then ok=true; else ok=false; fi
  if [[ ! -e $work/now ]]; then printf '%s' "$seen" >"$work/now"; lost=false; fi
  jq -cn --arg kind "$kind" --arg sku "$sku" --argjson n "$n" --argjson seen "$seen" --argjson now "$(<"$work/now")" \
    --argjson after "$(cart)" --argjson ok "$ok" --argjson lost "$lost" \
    '{op: {kind: $kind, sku: $sku, n: $n}, seen: $seen, now: $now, after: $after, ok: $ok, lost: $lost}' >>"$work/runs"
done

printf 'Running 6 commands at the same time\n'
before=$(cart)
adds=(4442:1 6143:2 4442:3 3141:1 6143:1 4442:2)
for line in "${adds[@]}"; do treichel_add "$line" >/dev/null & done
wait
jq -cn --argjson before "$before" --argjson after "$(cart)" \
  '{before: $before, after: $after, adds: [$ARGS.positional[] | split(":") | {sku: .[0], n: (.[1] | tonumber)}]}' --args "${adds[@]}" >"$work/parallel"

cp "$spec/Store.tla" "$spec/Live.tla" "$work"
jq -rn --slurpfile requests "$work/requests" --slurpfile runs "$work/runs" --slurpfile parallel "$work/parallel" --slurpfile limits "$work/limits" '
  def tla: if type == "object" then "[" + (to_entries | map("\(.key) |-> \(.value | tla)") | join(", ")) + "]"
    elif type == "array" then "<<" + (map(tla) | join(", ")) + ">>"
    elif type == "boolean" then (if . then "TRUE" else "FALSE" end)
    elif type == "number" then (floor | tostring)
    else tojson end;
  "---- MODULE LiveData ----", "EXTENDS Integers, TLC",
  "LiveLimit(s) == (\($limits[0] | to_entries | map("\(.key | tojson) :> \(.value)") | join(" @@ ")))[s]",
  "Requests == \($requests | tla)", "Runs == \($runs | tla)", "Parallel == \($parallel | tla)", "===="
' >"$work/LiveData.tla"
printf 'CONSTANTS\n  Limit <- LiveLimit\n  RaiseBySku = TRUE\n  CheckAll = TRUE\n' >"$work/Live.cfg"
java -cp "$TLA2TOOLS" tlc2.TLC -metadir "$work/states" -config "$work/Live.cfg" "$work/Live.tla" >"$work/out" 2>&1
if grep -q 'CHECKED' "$work/out" && ! grep -qE 'MISMATCH|^Error' "$work/out"; then
  printf 'ok    the store and the commands agree with the model\n'
  sed -n '/"CHECKED"/,/>>/p' "$work/out" | tr -d '<>",\n' | tr -s ' '
  printf '\n'
else
  sed -n '/^Starting/,$p' "$work/out"
  exit 1
fi
