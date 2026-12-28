# How it works

```mermaid
flowchart LR
  You -->|ask| Agent
  Agent -->|treichel search| Index[Local index]
  Agent -->|treichel search| Store[Store API]
  Agent -->|treichel add, set, remove| Store
  Agent -->|treichel open| Page[Cart page in your browser]
  You -->|check out| Page
```

The skill in [skills/treichel/SKILL.md](../skills/treichel/SKILL.md) tells the agent how to shop. The `treichel` command does the work with [lib/treichel.sh](../lib/treichel.sh) and [lib/search.awk](../lib/search.awk).

## The search

The search combines two lists. One comes from the store, which knows some synonyms. The other comes from a local index of about 7,000 available products, and it finds words in these cases:

- Missing accents and typos: `quejo mussarela`, `begramota`
- Words that sound the same: `xampu ceda` finds Shampoo Seda
- Plurals, joined words and shortened words: `pães`, `cocacola`, `refri`
- Different ways to write a size: `1 litro`, `1l`, `1000ml`

The first search builds the index in about four minutes. The tool updates it after 7 days, or when you run `treichel sync`. Prices always come from the store at the time of the search.

## The cart token

`treichel login` also accepts the `checkout.vtex.com` cookie or a store request copied as cURL. It keeps the cart ID and discards the rest.

Treat the token like a password. The store lets anyone who has it change the cart and read the name, email, phone and address on it. The tool protects it in these ways:

- It saves the token in `~/.config/treichel/cart`, outside this repository. Only your user can read the file.
- It does not accept the token as an argument, so the token stays out of your shell history and the process list.
- It sends the token only to the store, over HTTPS.
- It removes your personal data from every cart response before it prints anything.

`treichel logout` deletes the file. If the website starts a new cart, connect again.

## The TLA+ model of the cart

The store has no conditional write. You can change the cart on the website while a command runs, two commands can run at once, and an answer can get lost. [spec/Cart.tla](../spec/Cart.tla) models these cases, and TLC checks every order of events in small carts:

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

## Tests

```bash
tests/test.sh
```

The tests replace `curl` with a fake store. They do not use the network or your token.
