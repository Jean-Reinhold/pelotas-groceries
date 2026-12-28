# treichel-skills

Ask your coding agent for groceries, and it fills your cart at [Treichel Delivery](https://delivery.atacadotreichel.com.br), the online supermarket of Atacado Treichel in Pelotas, Brazil.

![An agent compares toilet paper by price per meter, adds two packs to the cart and opens the cart page](docs/media/papel.gif)

*You ask for cheap toilet paper that is still decent. The agent compares the price per roll and per meter, says that the store does not give the grammage, and adds the packs that you choose. [Download the video](docs/media/papel.mp4?raw=true). Waiting times are shortened.*

The agent uses the store's API. When the cart is ready, it opens the cart page in your browser, and you check out there. **It cannot place an order.** The code allows three checkout calls: read the cart, add items, and change quantities.

This is a personal project. Treichel did not make it and does not support it.

## Ask and show

| You ask | You get |
|---|---|
| [Qual o papel higiênico mais barato por rolo, com boa gramatura?](docs/examples.md#compare-products) | A comparison by roll and by meter, then 2 packs in the cart for R$ 27,08 |
| [Coloca no carrinho um churrasco para 6 pessoas, até R$ 300](docs/examples.md#plan-within-a-budget) | 12 products for R$ 280,05 |
| [Quero fazer 10 pães para 5 pessoas, monta o carrinho](docs/examples.md#shop-for-a-recipe) | 5 ingredients for R$ 19,72, and the recipe |

[See all three with videos and screenshots](docs/examples.md).

## Install

You need bash 3.2 or later, `curl`, `jq` and `awk`. The cart commands also need `flock` on Linux or `lockf` on macOS, which are normally installed.

1. Get the code and put the command on your `PATH`:

   ```bash
   git clone https://github.com/Jean-Reinhold/treichel-skills.git
   cd treichel-skills
   mkdir -p ~/.local/bin
   ln -s "$PWD/bin/treichel" ~/.local/bin/treichel
   ```

2. Link the skill into the skills folder of your agent. For Claude Code:

   ```bash
   mkdir -p ~/.claude/skills
   ln -s "$PWD/skills/treichel" ~/.claude/skills/treichel
   ```

3. Build the search index. This takes about four minutes:

   ```bash
   treichel sync
   ```

## Connect your cart

Do this once. Search works without it.

1. Open the store in your browser and sign in.
2. Open the browser console on that page.
3. Run `copy(JSON.parse(localStorage.orderform).id)`.
4. On macOS, run `pbpaste | treichel login && pbcopy </dev/null`. On another system, run `treichel login` and paste the token.

The token is the ID of your cart, not your password or your login session. Treat it like a password anyway, because the store lets anyone who has it read the name and address on the cart. [How the tool protects the token](docs/how-it-works.md#the-cart-token).

Then start your agent and ask:

> Coloca no carrinho um churrasco para 6 pessoas, até R$ 300

## Documentation

- [Examples](docs/examples.md): three recorded sessions, with the question, the answer and the cart
- [Commands](docs/commands.md): the `treichel` command and the bash SDK
- [How it works](docs/how-it-works.md): the fuzzy search, the cart token, and the TLA+ model of the cart

## License

MIT
