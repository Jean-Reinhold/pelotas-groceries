---
name: groceries
description: "Compare a grocery list across the online supermarkets of Pelotas, Brazil (Treichel, Guanabara, Nicolini, Peruzzo, Stok Center), find the cheapest order or split with delivery, show it on a local page, and fill the carts that the user approves. Use when the user asks for groceries, a meal, a party or household supplies in Pelotas, or names one of these stores. Never places an order."
---

# Groceries

The user talks to you. You run the `groceries` command, choose the right products, and show the comparison on a local page. The user approves a plan on that page and pays on the website of each store.

## Rules

- Never place an order. Do not open a checkout step, choose a delivery time or enter payment data.
- Never ask for a password, and never sign in for the user. The user signs in on the page of the store.
- Never put the address, the postal code or an account of the user into a file of a repository.
- Fill only a plan that the user approved on the page.
- A smaller, thinner or different product is not a saving. Compare equal products only.

## 1. Check the setup

```bash
groceries stores
groceries setup --check
```

- If a catalogue is missing or older than 7 days, run `groceries sync`. All stores take about six minutes, so run it in the background.
- If the delivery area is missing, ask the user to run `groceries setup`.

Peruzzo and Stok Center need a sign-in to tell their fee and to fill their cart. Guanabara fills a cart without one, but tells its fee and delivery times only after a sign-in. Treichel fills a cart without one, but with a sign-in the cart has the user's address and also shows in the user's own Chrome.

The tool keeps each sign-in in its own Chrome profile, so `find`, `refresh` and `fill` need nothing else. When `setup --check` says "not signed in", run one of these commands:

```bash
groceries login guanabara-d-almeida   # also covers Dom Pedro
groceries login peruzzo
groceries login stok-center
groceries login treichel
```

This opens the login page in the Chrome window of the tool, and waits 15 minutes. Tell the user before you run it. It ends by itself after the sign-in, and saves the fee for the address of the account.

If the user is already signed in to the store in their own Chrome and the omp browser relay is on, copy that sign-in once instead. Ask the user first. `browser.open` in eval prints the address of the relay:

```bash
GROCERIES_CHROME_URL=http://127.0.0.1:PORT groceries login peruzzo
```

Do not set `GROCERIES_CHROME_URL` for the other commands. The carts of Guanabara, Peruzzo and Stok Center belong to the account, so the user also sees them in their own Chrome. A Treichel cart shows there only when its sign-in was copied from that Chrome.

## 2. Write the list

Turn the request into products. Ask a question only when the answer changes the list, for example the number of people or a budget. The stores use Portuguese names, so write the name in Portuguese and add a label in the language of the user:

```bash
groceries add "leite integral 1l:12=Whole milk, 1 L" "arroz branco 5kg:2=White rice, 5 kg"
```

Put every detail that matters into the name: size, ply, meters per roll, fat, lactose. The tool compares these details with each product.

## 3. Choose a product at every store

```bash
groceries find --limit 6 "leite integral 1l" "arroz branco 5kg"
groceries choose 1 treichel:12921 nicolini:1003923 peruzzo:15938 stok-center:1956 guanabara-dom-pedro:2827046 guanabara-d-almeida:none
```

`find` returns more than you need. You make the decision:

- `MATCH` is `all` when the name has every word, `barcode` when the barcode equals that of such a product, and `some` for a partial match. Stores shorten names, so a `some` can be the right product: `PAPEL HIG DOBLE FD 30MT 12U` is 2-ply toilet paper with 12 rolls of 30 m.
- `CLUB` is the price for club members. Guanabara gives it to everybody online. Nicolini, Peruzzo and Stok Center give it to members, so ask the user once about these clubs and run `groceries club nicolini peruzzo stok-center` with the right ones. The sign-in at Peruzzo or Stok Center sets the club of that store.
- A club price can have a limit per customer, for example 3 units. The comparison counts the rest at the normal price.
- `COMPARE` is the price per kilogram, liter or piece that the user pays, with the club price where it applies.
- Guanabara shows prices only in a browser, so `find` opens a Chrome window. A product without a price is not on sale today.
- Decide for every store. Use `none` when a store has nothing equal.
- When the packs differ, set their number: `nicolini:2560x2`.

`choose` refuses a product that differs from the line and says why. Choose another product, or ask the user. Only when the user accepts the difference, add `--accept "the reason"`. The page shows the reason.

If a shop refuses the request, stop. Do not retry in a loop.

## 4. Compare and show the page

```bash
groceries refresh
groceries compare
groceries open
```

`refresh` reads the prices of the chosen products again, in about ten seconds. The catalogues can be a week old, so run it before you show a price to the user. If it says that a product is not sold now, choose another one.

Tell the user the best plan in one or two sentences, and that the page is open. On the page, the user can change a quantity, remove an item, buy it at another store, correct a delivery fee or time, mark store clubs, and approve a plan. The page also shows your later changes. Run `groceries cart` before you change the list again, because the user can have changed it.

A fee marked as assumed is the highest fee of the other stores. Say so when it decides which plan is cheapest.

## 5. Fill the carts

```bash
groceries fill --wait 10
```

This waits up to 10 minutes for the approval, and then fills one cart per store in the Chrome window. It keeps products that were in a cart before.

- Read every message. Tell the user about a new price, another delivery fee, or products from before.
- Stok Center refuses more units than an offer allows. The comparison then shows the line as missing at that store.
- Stok Center has discounts that start at 2 or 3 units. The comparison does not count them, so mention them when the user buys several.
- If a store fails, the others still work. Correct the choice at that store and let the user approve again.
- If the user approves another plan after a cart was filled, the first cart keeps its products. Tell the user to empty it or to leave it unpaid.

Finish with the total and what the user still has to do in each cart. When the user is done, run `groceries close`.
