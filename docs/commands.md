# Commands

Your agent uses the `treichel` command, and you can use it too. `treichel help` lists every option.

## Search and cart

```bash
treichel search "café torrado 500g" "leite integral 1l" ovos
treichel search --sort value "papel higiênico"
treichel search --department Carnes --max 40 costela
treichel offers --department Bebidas
treichel show 4442

treichel cart
treichel add 4442:2 6143
treichel set 4442:1
treichel remove 6143
treichel open

treichel departments
treichel catalog --department Hortifruti ./treichel-hortifruti
```

Each search term gets its own results, so quote a term that has several words. `COMPARE` is the price per kg, liter or unit, which the tool calculates from the size in the product name. `--sort value` puts the lowest one first.

When no product has all the words, `search` shows products that have some of them, and says so.

Put `--json` before `search` or a cart command to get JSON.

Quantities count packages. The store prices weighed products per kilogram, but the cart counts packages of an approximate weight.

`catalog` writes `catalog.csv`, `catalog.jsonl` and `metadata.json`. It waits 0.75 seconds between requests, so the full catalogue takes about ten minutes. It stops if the store denies access or limits the rate. Exit status 2 means that some products are missing, and `metadata.json` shows where.

Prices and availability can change before checkout, and they can depend on your address.

## Use the SDK in a script

```bash
source /path/to/treichel-skills/lib/treichel.sh
treichel_search "leite integral" 10 value | jq -r '.items[0].sku'
treichel_add 4442:2 | jq .items_total
```

Each function in [lib/treichel.sh](../lib/treichel.sh) prints JSON and returns a nonzero status on failure.
