# treichel-skills

An agent skill and a bash SDK for [Treichel Delivery](https://delivery.atacadotreichel.com.br), the online supermarket of Atacado Treichel in Pelotas, Brazil. Tell your agent what you need, and it searches the store, compares prices and fills your cart.

> Preciso de coisas para um churrasco para 6 pessoas, até R$ 300.

The agent works through the store's API and does not control a browser. When the cart is ready, it opens the cart page in your browser, and you check out there.

It cannot place an order. The code allows three checkout calls: read the cart, add items, and change quantities. You check out on the website.

This is a personal project. Treichel did not make it and does not support it.

## Install

You need bash 3.2 or later, `curl`, `jq` and `awk`. The cart commands also need `flock` on Linux or `lockf` on macOS, which are normally installed.

```bash
git clone https://github.com/Jean-Reinhold/treichel-skills.git
cd treichel-skills
mkdir -p ~/.local/bin
ln -s "$PWD/bin/treichel" ~/.local/bin/treichel
```

`~/.local/bin` must be on your `PATH`.

Then link the skill into the skills folder of your agent. For Claude Code:

```bash
mkdir -p ~/.claude/skills
ln -s "$PWD/skills/treichel" ~/.claude/skills/treichel
```

## Connect your cart

Do this once. Search works without it.

The token is the ID of your cart. The tool does not need your password or your login session, and it does not store them.

1. Open the store in your browser and sign in.
2. Open the browser console on that page.
3. Run `copy(JSON.parse(localStorage.orderform).id)`.
4. On macOS, run `pbpaste | treichel login && pbcopy </dev/null`. On another system, run `treichel login` and paste the token.

`treichel login` also accepts the `checkout.vtex.com` cookie or a store request copied as cURL. It keeps the cart ID and discards the rest.

Treat the token like a password. The store lets anyone who has it change the cart and read the name, email, phone and address on it. The tool protects it in these ways:

- It saves the token in `~/.config/treichel/cart`, outside this repository. Only your user can read the file.
- It does not accept the token as an argument, so the token stays out of your shell history and the process list.
- It sends the token only to the store, over HTTPS.
- It removes your personal data from every cart response before it prints anything.

`treichel logout` deletes the file. If the website starts a new cart, connect again.

## Use it from the terminal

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

### How the search works

The search combines two lists. One comes from the store, which knows some synonyms. The other comes from a local index of about 7,000 available products, and it finds words in these cases:

- Missing accents and typos: `quejo mussarela`, `begramota`
- Words that sound the same: `xampu ceda` finds Shampoo Seda
- Plurals, joined words and shortened words: `pães`, `cocacola`, `refri`
- Different ways to write a size: `1 litro`, `1l`, `1000ml`

The first search builds the index in about four minutes. The tool updates it after 7 days, or when you run `treichel sync`. Prices always come from the store at the time of the search.

Put `--json` before `search` or a cart command to get JSON.

Quantities count packages. The store prices weighed products per kilogram, but the cart counts packages of an approximate weight.

`catalog` writes `catalog.csv`, `catalog.jsonl` and `metadata.json`. It waits 0.75 seconds between requests, so the full catalogue takes about ten minutes. It stops if the store denies access or limits the rate. Exit status 2 means that some products are missing, and `metadata.json` shows where.

Prices and availability can change before checkout, and they can depend on your address.

## Use the SDK in a script

```bash
source lib/treichel.sh
treichel_search "leite integral" 10 value | jq -r '.items[0].sku'
treichel_add 4442:2 | jq .items_total
```

Each function in [lib/treichel.sh](lib/treichel.sh) prints JSON and returns a nonzero status on failure.

## Test

```bash
tests/test.sh
```

The tests replace `curl` with a fake store. They do not use the network or your token.

### The TLA+ model

The store has no conditional write. You can change the cart on the website while a command runs, two commands can run at once, and an answer can get lost. [spec/Cart.tla](spec/Cart.tla) models these cases, and TLC checks every order of events in small carts:

- `add` never changes another product.
- A command that changed another product never reports success.
- Parallel `add` commands all count, once each.
- Every command ends.

```bash
export TLA2TOOLS=/path/to/tla2tools.jar
spec/check.sh
spec/live.sh 40
```

`check.sh` also checks weaker designs and expects them to fail, so you can see that the model finds the bugs.

`live.sh` compares the model with the real store. It runs real commands on a new anonymous cart, adds website changes and lost answers, and lets TLC check each recorded step.

One case remains. If you remove a product on the website and add another one in the fraction of a second in which a command removes the same product, the command can remove the new one without a message. The store gives no way to prevent that.

## License

MIT
