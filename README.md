# pelotas-groceries

Tell your coding agent what you need. It finds the products at seven online supermarket branches in Pelotas, Brazil, works out where the whole list costs least with delivery, and fills the carts that you approve. You pay on the website of each store.

![You ask the agent for groceries. It compares seven stores, you approve a plan on the page, and the tool fills two carts](https://raw.githubusercontent.com/Jean-Reinhold/pelotas-groceries/films/main.gif)

The film comes from [the test](docs/testing.md#the-film) that runs on every change. The command and its page are real, and the stores are fakes.

It compares [Treichel](https://delivery.atacadotreichel.com.br), [Guanabara](https://smguanabaraonline.com.br) (Dom Pedro and D. Almeida), [GB Mix](https://gbmixonline.com.br), [Nicolini](https://pelotas.supernicolini.com.br), [Peruzzo](https://www.compreperuzzo.com.br/pelotas) and [Stok Center](https://www.stokonline.com.br).

**It cannot place an order.** This is a personal project. The stores did not make it and do not support it.

## How you use it

1. You ask: "Whole milk, rice, beans and coffee for the month."
2. The agent picks an equal product at each store. The tool refuses a product with another size, ply or kind, unless you accept the difference.
3. A page on your computer shows every price, the cheapest plan, and orders split over several stores.
4. You change quantities, stores and delivery fees on the page, and click **Ready, fill my cart**.
5. The tool fills one cart per store in a few seconds, without a browser. You open each cart from the page, check it and pay.
6. You click **I paid this order**, and its items leave the list. If you forget it, the tool asks before it fills a cart again.

## Install

You need Rust 1.89 or later, and Google Chrome to sign in to the stores.

```bash
git clone https://github.com/Jean-Reinhold/pelotas-groceries.git
cd pelotas-groceries
cargo install --locked --path .
```

Link the skill into the skills folder of your agent. For Claude Code:

```bash
mkdir -p ~/.claude/skills
ln -s "$PWD/skills/groceries" ~/.claude/skills/groceries
```

Then run the setup in your own terminal:

```bash
groceries setup
```

It asks for your postal code and neighbourhood, lets you sign in to the stores, and downloads the catalogues. The first download takes about seven minutes. After that, `groceries status` says what a store still needs.

## What each store can do

| Store | Prices | Delivery fee | Fill the cart |
|---|---|---|---|
| Treichel | Catalogue | Read for your postal code | Yes. After a sign-in, the cart has your address |
| Guanabara and GB Mix | Live, for each search | Read for the address of your account after you sign in, or assumed | Yes, after you sign in |
| Nicolini | Catalogue | Read for your neighbourhood | Yes |
| Peruzzo | Catalogue | Read for the address of your account | Yes, after you sign in |
| Stok Center | Catalogue, after you sign in | Read for the address of your account | Yes, after you sign in |

## Your data

Your list, your postal code and your store sign-ins stay in `~/.local/share/groceries`, which only your user can read. You type passwords only on the pages of the stores. A sign-in is a cookie that stays in that folder, so you sign in once. You can also [give the cookie yourself](docs/commands.md#set-up), without a browser window. To remove all sign-ins, delete `sessions.json` and the `chrome` folder there. Treichel gets your postal code to calculate the fee.

## Documentation

- [Commands](docs/commands.md)
- [How it works](docs/how-it-works.md): the stores, the search, the comparison and the carts
- [From the list to the payment](docs/workflow.md): the state chart, and what can never happen
- [Tests](docs/testing.md): the fake stores, the model and the film

## License

MIT
