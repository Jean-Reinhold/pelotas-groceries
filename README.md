# pelotas-groceries

Tell your coding agent what you need. It finds the products at six online supermarket branches in Pelotas, Brazil, works out where the whole list costs least with delivery, and fills the carts that you approve. You pay on the website of each store.

![The comparison page: one row per item with a photo and a price for each store, and the cheapest plan on the right](docs/page.png)

It compares [Treichel](https://delivery.atacadotreichel.com.br), [Guanabara](https://smguanabaraonline.com.br) (Dom Pedro and D. Almeida), [Nicolini](https://pelotas.supernicolini.com.br), [Peruzzo](https://www.compreperuzzo.com.br/pelotas) and [Stok Center](https://www.stokonline.com.br).

**It cannot place an order.** This is a personal project. The stores did not make it and do not support it.

## How you use it

1. You ask: "Whole milk, rice, beans and coffee for the month."
2. The agent picks an equal product at each store. The tool refuses a product with another size, ply or kind, unless you accept the difference.
3. A page on your computer shows every price, the cheapest plan, and orders split over several stores.
4. You change quantities, stores and delivery fees on the page, and click **Ready, fill my cart**.
5. The tool fills one cart per store in a few seconds, without a browser. You open each cart from the page, check it and pay.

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

It asks for your postal code and neighbourhood, lets you sign in to the stores, and downloads the catalogues. The first download takes about seven minutes.

## What each store can do

| Store | Prices | Delivery fee | Fill the cart |
|---|---|---|---|
| Treichel | Catalogue | Read for your postal code | Yes. After a sign-in, the cart has your address |
| Guanabara | Live, for each search | Read for the address of your account after you sign in, or assumed | Yes, after you sign in |
| Nicolini | Catalogue | Read for your neighbourhood | Yes |
| Peruzzo | Catalogue | Read for the address of your account | Yes, after you sign in |
| Stok Center | Catalogue, after you sign in | Read for the address of your account | Yes, after you sign in |

## Your data

Your list, your postal code and your store sign-ins stay in `~/.local/share/groceries`, which only your user can read. You type passwords only on the pages of the stores. A sign-in stays in that folder, so you sign in once. To remove all sign-ins, delete `sessions.json` and the `chrome` folder there. Treichel gets your postal code to calculate the fee.

## Documentation

- [Commands](docs/commands.md)
- [How it works](docs/how-it-works.md): the search, the comparison, the carts and the TLA+ model

## License

MIT
