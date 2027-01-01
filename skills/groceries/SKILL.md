---
name: groceries
description: "Compare a grocery list across the online supermarkets of Pelotas, Brazil (Treichel, Guanabara, GB Mix, Nicolini, Peruzzo, Stok Center), find the cheapest order or split with delivery, show it on a local page, and fill the carts that the user approves. Use when the user asks for groceries, a meal, a party or household supplies in Pelotas, or names one of these stores. Never places an order."
---

# Groceries

The user talks to you. You run the `groceries` command, choose the right products, and show the comparison on a local page. The user approves a plan on that page and pays on the website of each store.

## Rules

- Never place an order. Do not open a checkout step, choose a delivery time or enter payment data.
- Never ask for a password or a cookie, and never sign in for the user. The user signs in on the page of the store.
- Never put the address, the postal code or an account of the user into a file of a repository.
- Fill only a plan that the user approved on the page.
- A smaller, thinner or different product is not a saving. Compare equal products only.
- The commands ask the stores through their APIs. Do not drive a browser yourself for prices or carts.

## 1. Check the setup

```bash
groceries status
```

The last column has the next command for each store, or `ready`:

- `groceries sync STORE`: the catalogue is missing or older than 7 days. `groceries sync` without a store downloads every one of these. All stores take about six minutes, so run it in the background.
- `groceries login STORE`: the store does not accept the saved sign-in.
- `groceries address --cep CEP --neighbourhood NAME`: the tool does not know where the user lives. Ask the user for the postal code and the neighbourhood.

Guanabara, GB Mix, Peruzzo and Stok Center need a sign-in to tell their fee and to fill their cart. Stok Center needs it for its prices too. Treichel fills a cart without one, but with a sign-in the cart has the user's address. If the user does not want to sign in to a store, go on without it.

A sign-in is a cookie that the tool keeps. Use the first way that fits:

1. `groceries login peruzzo` opens the login page in a Chrome window, and waits 15 minutes. Tell the user before you run it. It ends by itself after the sign-in, and saves the fee for the address of the account. `guanabara-d-almeida` also covers Dom Pedro.
2. If the user is already signed in to the store in their own Chrome and the omp browser relay is on, copy that sign-in once instead. Ask the user first. `browser.open` in eval prints the address of the relay: `GROCERIES_CHROME_URL=http://127.0.0.1:PORT groceries login peruzzo`
3. If the computer has no Chrome, the user copies the `Cookie` header of a request to the store from the developer tools of a browser. The user then runs this in their own terminal, so that you never see the cookie: `pbpaste | groceries login peruzzo --cookie`

## 2. Write the list

Turn the request into products. Ask a question only when the answer changes the list, for example the number of people or a budget. The stores use Portuguese names, so write the name in Portuguese and add a label in the language of the user:

```bash
groceries add "leite integral 1l:12=Whole milk, 1 L" "arroz branco 5kg:2=White rice, 5 kg"
```

Put every detail that matters into the name: size, ply, meters per roll, fat, lactose. For goods that the store weighs, end the name with `kg` and give the kilograms as the quantity: `banana prata kg:2`. The tool compares these details with each product.

## 3. Choose a product at every store

```bash
groceries find --limit 6 "leite integral 1l" "arroz branco 5kg"
groceries choose 1 treichel:12921 nicolini:1003923 peruzzo:15938 stok-center:1956 guanabara-dom-pedro:2827046 guanabara-d-almeida:none gb-mix:none
```

`find` returns more than you need. You make the decision:

- `MATCH` is `all` when the name has every word, `barcode` when the barcode equals that of such a product, and `some` for a partial match. Stores shorten names, so a `some` can be the right product: `PAPEL HIG DOBLE FD 30MT 12U` is 2-ply toilet paper with 12 rolls of 30 m.
- `CLUB` is the price for club members. Guanabara gives it to everybody online. The sign-in at GB Mix, Peruzzo or Stok Center sets the club of that store. For Nicolini, ask the user once, and run `groceries club` with every club that the user is in.
- A club price can have a limit per customer, for example 3 units. The comparison counts the rest at the normal price.
- `BULK` is the price of each unit from a quantity on. `2+ R$ 4.29, 4+ R$ 3.79` means that 4 units cost R$ 3.79 each. The comparison counts it. Tell the user when one unit more makes the order cheaper.
- `COMPARE` is the price per kilogram, liter or piece that the user pays, with the club price where it applies.
- A product of Guanabara or GB Mix without a price is not on sale today.
- Decide for every store. Use `none` when a store has nothing equal.
- `SIZE` is what one unit in the cart holds. When it differs from the line, set the number of units: `nicolini:2560x2`. For 2 kg of a product with the size 0.1 kg, that is `x20`.

`choose` refuses a product that differs from the line and says why. Choose another product, or ask the user. Only when the user accepts the difference, add `--accept "the reason"`. The page shows the reason.

If a shop refuses the request, stop. Do not retry in a loop.

## 4. Compare and show the page

```bash
groceries refresh
groceries compare
groceries open
```

`refresh` reads the prices of the chosen products, the delivery fees and the first delivery times again, in about ten seconds. The catalogues can be a week old, so run it before you show a price to the user. If it says that a product is not sold now, choose another one.

Tell the user the best plan in one or two sentences, and that the page is open. Then go on with step 5 in the same turn. Its command waits for the user. On the page, the user can change a quantity, remove an item, buy it at another store, correct a delivery fee or time, mark store clubs, and approve a plan. The page also shows your later changes. Run `groceries cart` before you change the list again, because the user can have changed it.

When the user wants an item from one store, whatever it costs, run `groceries pick LINE STORE`. `groceries pick LINE any` undoes it.

A fee marked as assumed is the highest fee of the other stores. Say so when it decides which plan is cheapest.

## 5. Fill the carts

The button on the page starts the fill, and the page then shows a link to each cart. Run this command too, to get the messages:

```bash
groceries fill --wait 10
```

It waits up to 10 minutes for the approval. A second run changes nothing and prints the same messages.

- The user can have changed the list on the page. Tell the user the stores and the total that this command prints, and not the ones from `compare`.
- Read every message. Tell the user about a new price, another delivery fee, or products from before.
- A new plan takes the products of the last plan out of the old carts. It keeps what the user put there.
- If the products of the last fill are no longer in a cart, the command asks whether the user paid, and changes nothing. Ask the user. After a payment, run `groceries paid STORE`. If the user emptied the cart, run `groceries fill --again STORE`. Never guess, because a wrong answer buys everything twice.
- Stok Center refuses more units than an offer allows. The comparison then shows the line as missing at that store.
- If a store fails, the others still work. Correct the choice at that store and let the user approve again.

Then tell the user the address of the page with the links to the carts, and what is left to do in each cart.

## 6. After the payment

The user pays on the website of each store and then clicks **I paid this order** on the page. When the user tells you instead, run `groceries paid STORE`. The items of that order leave the list, so that nobody buys them twice. The other orders stay as they are.

When every order is paid, run `groceries close`.
