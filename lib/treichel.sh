# shellcheck shell=bash
#
# Bash SDK for the Treichel Delivery store. Needs curl, jq and awk. Works with bash 3.2.
# Source this file, then call the treichel_* functions. They print JSON.
#
# The SDK can read products and change cart quantities. It cannot place an order:
# _treichel_cart_request rejects every checkout call that is not on its list.

TREICHEL_HOST=https://delivery.atacadotreichel.com.br
TREICHEL_CART_FILE=${XDG_CONFIG_HOME:-$HOME/.config}/treichel/cart
TREICHEL_INDEX=${XDG_CACHE_HOME:-$HOME/.cache}/treichel
TREICHEL_SEARCH=/api/catalog_system/pub/products/search
TREICHEL_FIND=/api/io/_v/api/intelligent-search/product_search
TREICHEL_PAGE_SIZE=50
TREICHEL_PAGE_CAP=2500 # the store rejects offsets above this
TREICHEL_DELAY=0.75    # seconds between catalogue requests

_TREICHEL_LIB=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

# Turns store products into one flat object per SKU. Prices are in BRL.
# The store quotes weighed goods per kg, and package_price is the price of one unit in the cart.
# shellcheck disable=SC2016
_TREICHEL_PRODUCT_JQ='
def positive: if . != null and . > 0 then . else null end;
def number: gsub(","; ".") | tonumber;
# Reads the package content from a product name: [amount, "kg" | "l" | "un"], or null when it is not clear.
# The larger number wins in "Leve 12 Pague 11". A size plus a count can mean either, so it gives null.
def content:
  [scan("(?i)(?:([0-9]+) ?x ?)?([0-9]+(?:[.,][0-9]+)?) ?(kg|gramas|gr|g|ml|litros|litro|lt|l)\\b")
    | ((.[0] // "1") | tonumber) as $times | (.[2] | ascii_downcase) as $u
    | (.[1] | number) * $times * (if $u == "kg" or ($u | startswith("l")) then 1 else 0.001 end)
    | [., (if $u == "ml" or ($u | startswith("l")) then "l" else "kg" end)]] as $sizes
  | [scan("(?i)([0-9]+) ?(?:unidades|unidade|unid|un|rolos|rolo|cápsulas|sachês|folhas|pares|fraldas)\\b|\\bc/? ?([0-9]+)\\b")
    | (.[0] // .[1]) | tonumber] as $counts
  # "Leve 12 Pague 11 Rolos", "Lv4 Pg3" and "L12 P11" give the first number.
  | ($counts + [scan("(?i)\\b(?:leve|lv|l)[ .]?([0-9]+) ?(?:unidades|unid|un|rolos)? ?(?:pague|pg|p)[ .]?[0-9]") | .[0] | tonumber]) as $counts
  | test("(?i)\\b(?:leve|lv|l[ .]?[0-9]+ ?p[ .]?[0-9])(?![a-z])") as $deal
  | if test("[0-9]\\.[0-9]{3}") then null
    elif $sizes != [] then
      if ($counts | any(. > 1)) or (($sizes | unique | length) > 1 and ($deal | not)) or ($sizes | map(.[1]) | unique | length) > 1
      then null else $sizes | max end
    elif $counts != [] and (($counts | unique | length) == 1 or $deal) then [($counts | max), "un"]
    else null end;
def skus: . as $p
  | (($p.categories // []) | max_by(split("/") | length) // "" | split("/") | map(select(. != ""))) as $c
  | $p.items[] | . as $i
  | (first($i.sellers[] | select(.sellerDefault)) // $i.sellers[0]) as $s
  | $s.commertialOffer as $o
  | ($i.unitMultiplier // 1) as $m
  | ($i.nameComplete // $p.productName) as $name
  | {
      sku: $i.itemId, product_id: $p.productId, name: $name, brand: $p.brand,
      department: $c[0], category: $c[1], subcategory: $c[2],
      available: (if $o.IsAvailable == null then ($o.AvailableQuantity // 0) > 0 else $o.IsAvailable end),
      package_price: (($o.FullSellingPrice | positive)
        // (($o.Price | positive) | if . then (. * $m * 100 + 0.0001 | floor) / 100 else null end)),
      unit_price: ($o.Price | positive), list_unit_price: ($o.ListPrice | positive),
      unit: $i.measurementUnit, package_size: $m, ean: $i.ean,
      url: ($p.link | if startswith("/") then $host + . else . end), image_url: $i.images[0].imageUrl,
      description: $p.description
    }
  | ($name | content) as $named
  # The store lists some packs by weight by mistake, for example a pack of 24 paper rolls.
  | (if .unit != "un" and ($named[1] != "un" or $named[0] == 1) then [.package_size, .unit] else $named end) as $content
  | .compare_unit = (if .package_price then $content[1] else null end)
  | .compare_price = (if .compare_unit == null or $content[0] <= 0 then null
      else .package_price / $content[0] * 100 | round / 100 end);
'

# Sorts products. Mixed units come in groups, with the most common unit first.
# shellcheck disable=SC2016
_TREICHEL_SORT_JQ='def on_offer: .list_unit_price != null and .unit_price != null and .list_unit_price > .unit_price;
def order($sort):
  if $sort == "price" then sort_by(.package_price)
  elif $sort == "discount" then map(select(on_offer)) | sort_by(.unit_price / .list_unit_price)
  elif $sort == "value" then group_by(.compare_unit) | sort_by(.[0].compare_unit == null, -length) | map(sort_by(.compare_price)) | add // []
  else . end;'

# Selects departments of the category tree by ID or part of the name. An empty $d selects all.
# shellcheck disable=SC2016
_TREICHEL_DEPARTMENT_JQ='def departments: .[]
  | select($d == "" or (.id | tostring) == $d or (.name | ascii_downcase | contains($d | ascii_downcase)));'

# Keeps only the cart lines and totals. The raw response also has the name, email, phone and address.
# shellcheck disable=SC2016
_TREICHEL_CART_JQ='{
  items: [.items | to_entries[] | .key as $index | .value | {
    index: $index, sku: .id, name, quantity, unit: .measurementUnit, package_size: .unitMultiplier,
    package_price: (.sellingPrice / 100), total: ((.priceDefinition.total // (.sellingPrice * .quantity)) / 100),
    available: (.availability == "available"), gift: (.isGift // false)
  }],
  items_total: (([.totalizers[] | select(.id == "Items" or .id == "Discounts") | .value] | add // 0) / 100)
}'

_treichel_error() { printf 'treichel: %s\n' "$*" >&2; }

# _treichel_http METHOD PATH [BODY] [HEADERS_FILE]
# The URL goes to curl on stdin because a cart URL contains the cart ID, and ps shows arguments.
_treichel_http() {
  local args
  args=(-q --silent --show-error --fail --globoff --proto '=https' --max-time 45
    --request "$1" --dump-header "${4:-/dev/null}" --config -)
  if [[ -n ${3-} ]]; then args+=(--header 'Content-Type: application/json' --data-raw "$3"); fi
  printf 'url = "%s%s"\n' "$TREICHEL_HOST" "$2" | curl "${args[@]}"
}

# _treichel_cart_request CART_ID METHOD ACTION [BODY]
# This is the only function that calls the checkout API. Keep the list as short as it is.
_treichel_cart_request() {
  local response
  case "$2 $3" in
    'GET ' | 'POST /items' | 'POST /items/update') ;;
    *) _treichel_error "refused: $2 $3 is not a cart operation"; return 1 ;;
  esac
  response=$(_treichel_http "$2" "/api/checkout/pub/orderForm/$1$3" "${4-}") || return 1
  printf '%s' "$response" | jq -ce "$_TREICHEL_CART_JQ"
}

_treichel_cart_id() {
  local id=
  if [[ -r $TREICHEL_CART_FILE ]]; then read -r id <"$TREICHEL_CART_FILE"; fi
  if [[ ! $id =~ ^[0-9a-fA-F]{32}$ ]]; then
    _treichel_error 'no cart token. Run: treichel login'
    return 1
  fi
  printf '%s' "$id"
}

# treichel_login <TEXT
# Finds the cart ID in the text on stdin, checks it with the store, and saves it. Prints the cart.
# The text can be the bare ID, the checkout.vtex.com cookie, or a request copied as cURL.
treichel_login() {
  local text id cart tmp
  local cookie='__ofid=([0-9a-fA-F]{32})' bare='^[[:space:]"]*([0-9a-fA-F]{32})[[:space:]"]*$'
  text=$(cat)
  if [[ $text =~ $cookie || $text =~ $bare ]]; then
    id=${BASH_REMATCH[1]}
  else
    _treichel_error 'found no cart token in the input'
    return 1
  fi
  cart=$(_treichel_cart_request "$id" GET '') || return 1
  (
    umask 077
    mkdir -p "$(dirname "$TREICHEL_CART_FILE")" &&
      tmp=$(mktemp "$TREICHEL_CART_FILE.XXXXXX") &&
      printf '%s\n' "$id" >"$tmp" &&
      mv -f "$tmp" "$TREICHEL_CART_FILE"
  ) || return 1
  printf '%s\n' "$cart"
}

treichel_logout() { rm -f "$TREICHEL_CART_FILE"; }

treichel_cart() {
  local id
  id=$(_treichel_cart_id) || return 1
  _treichel_cart_request "$id" GET ''
}

# _treichel_lines DEFAULT_QUANTITY SKU[:QUANTITY]...
# Prints [{sku, quantity}] and adds up repeated SKUs.
_treichel_lines() {
  local default=$1 line quantity
  shift
  if (($# == 0)); then _treichel_error 'give at least one SKU'; return 1; fi
  for line in "$@"; do
    quantity=$default
    if [[ $line == *:* ]]; then quantity=${line#*:}; fi
    if [[ ! ${line%%:*} =~ ^[0-9]+$ || ! $quantity =~ ^(0|[1-9][0-9]{0,3})$ ]]; then
      _treichel_error "invalid item '$line'. Use SKU or SKU:QUANTITY"
      return 1
    fi
    printf '%s %s\n' "${line%%:*}" "$quantity"
  done | jq -cRn '[inputs | split(" ") | {sku: .[0], quantity: (.[1] | tonumber)}]
    | group_by(.sku) | map({sku: .[0].sku, quantity: (map(.quantity) | add)})'
  return "${PIPESTATUS[0]}"
}

# Waits until no other command on this computer changes the cart. The lock is on file descriptor 9.
_treichel_lock() {
  if command -v flock >/dev/null; then flock -w 60 9; else lockf -s -t 60 9; fi && return
  _treichel_error 'another command is still changing the cart. Nothing changed'
  return 1
}

# _treichel_write CART_ID ACTION BODY
# Sends one change and prints the new cart. The store can apply a change whose response gets lost.
# This function then reads the cart again. It never repeats the change.
_treichel_write() {
  _treichel_cart_request "$1" POST "$2" "$3" && return
  _treichel_error 'the store did not confirm the change. Reading the cart again'
  _treichel_cart_request "$1" GET '' && return
  _treichel_error 'the state of the cart is unknown. Run "treichel cart" before you try again'
  return 1
}

# _treichel_change add|set|remove LINES
# spec/Cart.tla models this function. Change them together.
#
# The store has no conditional write, and the user can change the cart on the website at the same time.
# POST /items names a SKU and keeps the larger quantity, so it cannot change another product.
# POST /items/update names a line number, so it can hit another product when lines move.
# This function uses it only to lower a quantity, and then compares the whole cart.
_treichel_change() {
  local id mode=$1 lines=$2
  id=$(_treichel_cart_id) || return 1
  (
    _treichel_lock || return 1
    before=$(_treichel_cart_request "$id" GET '') || return 1
    plan=$(jq -cn --argjson cart "$before" --argjson lines "$lines" --arg mode "$mode" '
      [$cart.items[] | select(.gift | not)] as $items
      | [$lines[] | . as $l | [$items[] | select(.sku == $l.sku)] as $own | ($own | map(.quantity) | add // 0) as $have
        | {sku, have: $have, lines: ($own | length), index: $own[0].index, want: (.quantity + (if $mode == "add" then $have else 0 end))}] as $targets
      | ($targets | map({(.sku): .want}) | add) as $want
      | {
          missing: [$targets[] | select($mode == "remove" and .lines == 0) | .sku],
          split: [$targets[] | select(.lines > 1) | .sku],
          want: $want,
          lower: [$targets[] | select(.want < .have) | {index, quantity: .want}],
          raise: [$targets[] | select(.want > .have) | {id: .sku, quantity: .want, seller: "1"}],
          after_lower: [$items[] | {sku, quantity: ([.quantity, $want[.sku] // .quantity] | min)} | select(.quantity > 0)]
        }') || return 1
    problem=$(jq -r 'if .missing != [] then "not in the cart: \(.missing | join(", "))"
      elif .split != [] then "the cart has several lines of the same SKU. Change these on the website: \(.split | join(", "))"
      else empty end' <<<"$plan")
    if [[ -n $problem ]]; then _treichel_error "$problem"; return 1; fi

    after=$before
    body=$(jq -c 'select(.lower != []) | {orderItems: .lower}' <<<"$plan")
    if [[ -n $body ]]; then
      after=$(_treichel_write "$id" /items/update "$body") || return 1
      problem=$(jq -rn --argjson cart "$after" --argjson plan "$plan" '
        [$cart.items[] | select(.gift | not) | {sku, quantity}] as $got | $plan.after_lower as $expected
        | select($got != $expected)
        | ($got | map({(.sku): .quantity}) | add // {}) as $g | ($expected | map({(.sku): .quantity}) | add // {}) as $e
        | [($g + $e | keys[]) | select(($g[.] // 0) != ($e[.] // 0)) | "SKU \(.): expected \($e[.] // 0), the cart has \($g[.] // 0)"]
        | if . == [] then "The order of the products changed" else join("\n") end')
      if [[ -n $problem ]]; then
        printf '%s\n' "$after"
        _treichel_error "the cart changed at the same time, for example on the website. Check every product in it"$'\n'"$problem"
        return 1
      fi
    fi
    body=$(jq -c 'select(.raise != []) | {orderItems: .raise}' <<<"$plan")
    if [[ -n $body ]]; then after=$(_treichel_write "$id" /items "$body") || return 1; fi

    printf '%s\n' "$after"
    problem=$(jq -rn --argjson cart "$after" --argjson plan "$plan" '$plan.want | to_entries[] | . as $t
      | ([$cart.items[] | select(.sku == $t.key and (.gift | not)) | .quantity] | add // 0) as $got
      | select($got != $t.value) | "SKU \($t.key): expected \($t.value), the cart has \($got)"')
    if [[ -n $problem ]]; then
      _treichel_error "the store did not accept every quantity"$'\n'"$problem"
      return 1
    fi
  ) 9>"$TREICHEL_CART_FILE.lock"
}

# treichel_add SKU[:QUANTITY]...
# Adds to the quantity already in the cart. The store's own add call keeps the larger number instead.
treichel_add() {
  local line lines
  for line in "$@"; do
    if [[ $line == *:0 ]]; then _treichel_error "'$line' adds nothing"; return 1; fi
  done
  lines=$(_treichel_lines 1 "$@") || return 1
  _treichel_change add "$lines"
}

# treichel_set SKU:QUANTITY...
# Quantity 0 removes the SKU.
treichel_set() {
  local line lines
  for line in "$@"; do
    if [[ $line != *:* ]]; then _treichel_error "'$line' has no quantity. Use SKU:QUANTITY"; return 1; fi
  done
  lines=$(_treichel_lines 0 "$@") || return 1
  _treichel_change set "$lines"
}

# treichel_remove SKU...
treichel_remove() {
  local line lines
  for line in "$@"; do
    if [[ $line == *:* ]]; then _treichel_error "remove takes SKUs only. To lower a quantity, use: treichel set $line"; return 1; fi
  done
  lines=$(_treichel_lines 0 "$@") || return 1
  _treichel_change remove "$lines"
}

# treichel_sync
# Downloads the available products to the search index. Takes about four minutes.
treichel_sync() (
  dir=$(mktemp -d "${TMPDIR:-/tmp}/treichel.XXXXXX") || return 1
  trap 'rm -rf "$dir"' EXIT
  printf 'Updating the search index. This takes about four minutes.\n' >&2
  treichel_categories >"$dir/departments.json" || return 1
  jq -r '.[] | "\(.url | split("/") | last) \(.name)"' "$dir/departments.json" >"$dir/slugs"
  while read -r slug name; do
    page=1 pages=1
    while ((page <= pages)); do
      sleep "$TREICHEL_DELAY"
      _treichel_http GET "$TREICHEL_FIND/category-1/$slug/?query=&count=100&page=$page&locale=pt-BR&hideUnavailableItems=true" >"$dir/page" || {
        _treichel_error "could not read page $page of $name. The search index did not change"
        return 1
      }
      pages=$(jq '(.recordsFiltered / 100 | ceil)' "$dir/page") || return 1
      jq -c --arg host "$TREICHEL_HOST" --arg department "$name" \
        "$_TREICHEL_PRODUCT_JQ"' .products[] | skus | .department = $department | del(.description)' "$dir/page" >>"$dir/products" || return 1
      page=$((page + 1))
    done
  done <"$dir/slugs"
  jq -cn 'reduce inputs as $p ({}; if has($p.sku) then . else .[$p.sku] = $p end) | .[]' "$dir/products" >"$dir/products.jsonl" &&
    jq -r '[.sku, .name, "\(.brand) \(.subcategory) \(.category) \(.department) \(.ean)"] | map(gsub("[\\t\\n\\r]"; " ")) | @tsv' "$dir/products.jsonl" |
    LC_ALL=C awk -v mode=index -f "$_TREICHEL_LIB/search.awk" >"$dir/words.tsv" || return 1
  mkdir -p "$TREICHEL_INDEX" || return 1
  for file in departments.json words.tsv products.jsonl; do mv -f "$dir/$file" "$TREICHEL_INDEX/$file" || return 1; done
  printf 'Indexed %s products.\n' "$(jq -n '[inputs] | length' "$TREICHEL_INDEX/products.jsonl")" >&2
)

# treichel_search QUERY [LIMIT] [SORT] [DEPARTMENT] [MAX_PRICE]
# Prints {query, total, match, items} with available SKUs. LIMIT is 1 to 50.
# Combines a fuzzy search in the local index with the store's search, which knows synonyms.
# The items have the current prices of the store.
# SORT is relevance, price, value or discount. value puts the lowest price per kg, liter or unit first.
# discount returns only products on offer. DEPARTMENT is an ID or part of a name.
# match is "some" when no product has all the words. Those items are often wrong.
# QUERY can be empty with a department or with SORT discount.
treichel_search() (
  query=${1-} limit=${2:-10} sort=${3:-relevance} department=${4-} max=${5:-0}
  if [[ ! $limit =~ ^([1-9]|[1-4][0-9]|50)$ ]]; then _treichel_error 'the limit must be 1 to 50'; return 1; fi
  if [[ ! $max =~ ^[0-9]+([.][0-9]+)?$ ]]; then _treichel_error 'the maximum price must be a number such as 20 or 9.90'; return 1; fi
  if [[ ! $sort =~ ^(relevance|price|value|discount)$ ]]; then _treichel_error 'sort must be relevance, price, value or discount'; return 1; fi
  if [[ ! $query =~ [^[:space:]] ]]; then
    query=
    if [[ -z $department && $sort != discount ]]; then _treichel_error 'give a search term'; return 1; fi
  fi
  if [[ -z $(find "$TREICHEL_INDEX/products.jsonl" -mtime -7 2>/dev/null) ]]; then
    treichel_sync || { [[ -s $TREICHEL_INDEX/products.jsonl ]] && _treichel_error 'using the old search index'; } || return 1
  fi
  names=$(jq -c --arg d "$department" "$_TREICHEL_DEPARTMENT_JQ"' [departments | .name]' "$TREICHEL_INDEX/departments.json") || return 1
  if [[ $names == '[]' ]]; then _treichel_error "unknown department '$department'. Run: treichel departments"; return 1; fi

  dir=$(mktemp -d "${TMPDIR:-/tmp}/treichel.XXXXXX") || return 1
  trap 'rm -rf "$dir"' EXIT
  : >"$dir/ranks"
  echo '{"products": []}' >"$dir/store"
  if [[ -n $query ]]; then
    LC_ALL=C TREICHEL_QUERY=$query awk -v mode=query -f "$_TREICHEL_LIB/search.awk" "$TREICHEL_INDEX/words.tsv" |
      sort -t $'\t' -k2,2nr >"$dir/ranks" || return 1
    _treichel_http GET "$TREICHEL_FIND/?query=$(jq -rn --arg q "$query" '$q | @uri')&count=50&page=1&locale=pt-BR&hideUnavailableItems=true" >"$dir/store" || return 1
  fi
  # A product gets points for its place in each list. The store's list counts only when it matched all the words.
  jq -c --arg host "$TREICHEL_HOST" --arg query "$query" --arg sort "$sort" --argjson limit "$limit" --argjson max "$max" \
    --argjson departments "$names" --rawfile ranks "$dir/ranks" --slurpfile index "$TREICHEL_INDEX/products.jsonl" \
    "$_TREICHEL_PRODUCT_JQ$_TREICHEL_SORT_JQ"'
    (if .operator == "or" then [] else [.products[] | skus | select(.available) | del(.description)] end) as $store
    | [$ranks | split("\n")[] | select(. != "") | split("\t") | {sku: .[0], score: (.[1] | tonumber), all: (.[2] == "1")}] as $local
    | ([$local[] | select(.all)]) as $full
    | (($full[0].score // 0) * 0.8) as $close
    | (if $sort == "relevance" then $full else [$full[] | select(.score >= $close)] end) as $good
    | (if $query == "" then [$index[].sku]
       elif $good == [] and $store == [] then [$local[].sku]
       elif $good != [] and $sort != "relevance" then [$good[].sku]
       else reduce (($good | to_entries[] | {sku: .value.sku, points: (1 / (10 + .key))}),
           ($store | to_entries[] | {sku: .value.sku, points: (0.7 / (10 + .key))})) as $p ({}; .[$p.sku] += $p.points)
         | to_entries | sort_by(-.value) | map(.key) end) as $order
    | (reduce ($index[], $store[]) as $p ({}; .[$p.sku] = $p)) as $products
    | [$order[] | $products[.] | select(. != null and .package_price != null)
        | select((.department | IN($departments[])) and ($max == 0 or .package_price <= $max))] | order($sort)
    | {query: $query, total: length, match: (if $query == "" or $good != [] or $store != [] then "all" else "some" end),
       items: .[:$limit], live: [$store[].sku]}' "$dir/store" >"$dir/result" || return 1

  # The index can be days old, so read the current price of the products that the store did not just return.
  old=$(jq -r '([.items[].sku] - .live)[]' "$dir/result")
  echo '[]' >"$dir/current"
  if [[ -n $old ]]; then
    # shellcheck disable=SC2086
    treichel_show $old >"$dir/current" || return 1
  fi
  jq -c --argjson max "$max" --arg sort "$sort" --slurpfile current "$dir/current" "$_TREICHEL_SORT_JQ"'
    ($current[0] | INDEX(.sku)) as $now | .live as $live | del(.live)
    | .items |= ([.[] | if .sku | IN($live[]) then . else $now[.sku] // empty end | del(.description)
        | select(.available and ($max == 0 or .package_price <= $max))] | order($sort))' "$dir/result"
)

# treichel_show SKU...
treichel_show() {
  local sku query='' response
  if (($# == 0 || $# > 50)); then _treichel_error 'give 1 to 50 SKUs'; return 1; fi
  for sku in "$@"; do
    if [[ ! $sku =~ ^[0-9]+$ ]]; then _treichel_error "invalid SKU '$sku'"; return 1; fi
    query="$query&fq=skuId:$sku"
  done
  response=$(_treichel_http GET "$TREICHEL_SEARCH?_from=0&_to=49$query") || return 1
  printf '%s' "$response" | jq -c --arg host "$TREICHEL_HOST" \
    "$_TREICHEL_PRODUCT_JQ"' [.[] | skus | select(.sku | IN($ARGS.positional[]))]' --args "$@"
}

# Prints the category tree, three levels deep.
treichel_categories() { _treichel_http GET /api/catalog_system/pub/category/tree/3; }

# _treichel_page DIR PATH START SIZE
# Appends one page of products to DIR/products and sets _treichel_total.
# Returns 2 when the store denies access or limits the rate. The caller must stop then.
_treichel_page() {
  local dir=$1 path=$2 start=$3 size=$4 attempt status
  for attempt in 1 2; do
    sleep "$TREICHEL_DELAY"
    if _treichel_http GET "$TREICHEL_SEARCH?_from=$start&_to=$((start + size - 1))&fq=C:/$path&O=OrderByNameASC" \
      '' "$dir/headers" >"$dir/page" 2>"$dir/error"; then
      _treichel_total=$(tr -d '\r' <"$dir/headers" | awk -F/ 'tolower($0) ~ /^resources:/ {print $2}')
      if [[ ! $_treichel_total =~ ^[0-9]+$ ]]; then _treichel_error 'the response has no product count'; return 1; fi
      jq -c --arg host "$TREICHEL_HOST" --arg root "${path%%/*}" \
        "$_TREICHEL_PRODUCT_JQ"' .[] | skus | . + {root: $root}' "$dir/page" >>"$dir/products"
      return
    fi
    status=$(awk '/^HTTP/ {code = $2} END {print code}' "$dir/headers")
    case $status in
      401 | 403 | 429) _treichel_error "the store returned HTTP $status. Stopped."; return 2 ;;
    esac
    if ((attempt == 1)); then sleep 4; fi
  done
  # Some pages fail at full size. Two half pages isolate the bad part.
  if ((size > 25)); then
    _treichel_page "$dir" "$path" "$start" 25 || return
    _treichel_page "$dir" "$path" "$((start + 25))" 25
    return
  fi
  _treichel_error "skipped products $start to $((start + size - 1)) of category $path: $(<"$dir/error")"
  return 1
}

# _treichel_walk DIR PATH
# Downloads one category. Splits it into its children when it is above the page cap.
_treichel_walk() {
  local dir=$1 path=$2 total start child children result=0
  _treichel_page "$dir" "$path" 0 "$TREICHEL_PAGE_SIZE" || return
  total=$_treichel_total
  if ((total > TREICHEL_PAGE_CAP)); then
    children=$(jq -r --arg path "$path" \
      'reduce ($path | split("/")[:-1][]) as $id ({children: .}; first(.children[] | select(.id == ($id | tonumber))))
      | .children[].id' "$dir/tree")
    for child in $children; do
      _treichel_walk "$dir" "$path$child/" || result=$?
      if ((result == 2)); then return 2; fi
    done
    return "$result"
  fi
  for ((start = TREICHEL_PAGE_SIZE; start < total; start += TREICHEL_PAGE_SIZE)); do
    _treichel_page "$dir" "$path" "$start" "$TREICHEL_PAGE_SIZE" || result=$?
    if ((result == 2)); then return 2; fi
  done
  return "$result"
}

# treichel_catalog OUTPUT_DIR [DEPARTMENT]
# Writes catalog.csv, catalog.jsonl and metadata.json. DEPARTMENT is an ID or part of a name.
# Prints the metadata. Returns 2 when the export is incomplete.
treichel_catalog() (
  out=$1 department=${2-}
  if [[ -e $out/catalog.csv || -e $out/catalog.jsonl || -e $out/metadata.json ]]; then
    _treichel_error "$out already has a catalogue. Choose another folder."
    return 1
  fi
  dir=$(mktemp -d "${TMPDIR:-/tmp}/treichel.XXXXXX") || return 1
  trap 'rm -rf "$dir"' EXIT
  treichel_categories >"$dir/tree" || return 1
  jq -r --arg d "$department" "$_TREICHEL_DEPARTMENT_JQ"' departments | "\(.id) \(.name)"' "$dir/tree" >"$dir/roots"
  if [[ ! -s $dir/roots ]]; then
    _treichel_error "unknown department '$department'. Run: treichel departments"
    return 1
  fi
  touch "$dir/products" "$dir/expected"
  while read -r root name; do
    printf 'Downloading %s\n' "$name" >&2
    _treichel_page "$dir" "$root/" 0 1
    result=$?
    if ((result == 2)); then break; fi
    if ((result != 0)); then _treichel_total=null; fi
    jq -cn --arg id "$root" --arg name "$name" --argjson expected "$_treichel_total" \
      '{id: $id, name: $name, expected: $expected}' >>"$dir/expected"
    _treichel_walk "$dir" "$root/"
    if (($? == 2)); then break; fi
  done <"$dir/roots"

  mkdir -p "$out" || return 1
  jq -cs 'unique_by(.sku) | sort_by(.department, .category, .name)[] | del(.root)' "$dir/products" >"$out/catalog.jsonl"
  # Excel needs the byte order mark, and it runs cells that start with these characters as formulas.
  {
    printf '\357\273\277'
    jq -rn '
      ["sku", "name", "brand", "department", "category", "subcategory", "available", "package_price", "unit_price",
       "list_unit_price", "unit", "package_size", "compare_price", "compare_unit", "ean", "product_id", "url", "image_url", "description"] as $columns
      | $columns, (inputs | [.[$columns[]]] | map(if type == "string" and test("^[=+@\\t\\r-]") then "\u0027" + . else . end))
      | @csv' "$out/catalog.jsonl"
  } >"$out/catalog.csv"
  jq -n --arg source "$TREICHEL_HOST" --slurpfile products "$dir/products" --slurpfile expected "$dir/expected" \
    --argjson roots "$(jq -Rn '[inputs] | length' "$dir/roots")" '
    ($products | unique_by(.product_id)) as $distinct
    | ($expected | map(. as $e | . + {found: ([$products[] | select(.root == $e.id) | .product_id] | unique | length)})) as $departments
    | {source: $source, finished_at: (now | todate), products: ($distinct | length),
       available: ([$distinct[] | select(.available)] | length),
       complete: (($departments | length) == $roots and all($departments[]; .expected == .found)),
       departments: $departments}' >"$out/metadata.json"
  cat "$out/metadata.json"
  jq -e .complete "$out/metadata.json" >/dev/null || return 2
)
