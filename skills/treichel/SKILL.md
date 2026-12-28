---
name: treichel
description: "Shop at Treichel Delivery, the online supermarket of Atacado Treichel in Pelotas, Brazil, through chat: find products, compare prices, find offers, plan a grocery list, and add, change or remove items in the user's cart. Use when the user mentions Treichel, or asks for groceries, a meal, a party or household supplies to buy there. Never places an order."
---

# Treichel

The user talks to you, and you do the shopping with the `treichel` command. Do not use a browser to search or to change the cart. When the cart is ready, open it on the website for the user with `treichel open`.

## Rules

- Never place an order. After `treichel open`, do not click anything on the page, choose a delivery time or enter payment data. The user checks out.
- Never print, read or repeat the cart token. Do not open `~/.config/treichel/cart`. Anyone who has the token can read the user's name and address.
- Change only what the user asked for. The cart can contain items that the user added on the website.

## Understand the request

The search matches words, also with typos and without accents. It does not understand a request such as "things for a barbecue". Turn the request into products first, then search for each product in Portuguese.

- "Churrasco para 6" becomes `"costela bovina" "linguiça para churrasco" "carvão" "sal grosso" "pão de alho" "cerveja lata"`.
- "Something for breakfast" becomes `"café torrado" "leite integral" "pão de forma" "ovos" "banana"`.

Ask a question only when the answer changes the list, for example the number of people or a budget. Choose sensible products for the rest and say what you chose.

## Search

Put the whole list in one command. Quote each term.

```bash
treichel search --limit 5 "café torrado 500g" "leite integral 1l" "ovos"
treichel search --sort value "papel higiênico folha dupla"
treichel search --department Carnes --max 40 "costela"
treichel search --department Hortifruti ""
treichel offers --department Bebidas
treichel show 4442
```

- `--limit` is the number of results per term, from 1 to 50. The default is 10.
- `PRICE` is what one unit in the cart costs, in BRL.
- `COMPARE` is the price per kg, liter or unit. Use it to compare packages of different sizes. A `-` means that the name does not give a clear size.
- `CATEGORY` shows what the product is. Use it to discard wrong matches, such as dog food in a search for meat.
- If the user wants a low price and good quality, compare only similar products. For paper, the store does not give the grammage (`gramatura`). Use the ply (`folha dupla`, `folha tripla`) as the closest sign, compare the price per roll and per meter, and tell the user that the grammage is unknown.

The first search on a computer, and one search every 7 days, updates the search index. That takes about four minutes, so allow ten minutes for the command or run `treichel sync` in the background first. All other searches take one or two seconds per term.

When the results are poor:

1. Name the exact product. `leite integral` finds milk, but `leite` also finds condensed milk.
2. If the command says that no product has all the words, do not use those results without checking them. Search again with fewer words.
3. Try another Portuguese name. Examples: `aipim` or `mandioca`, `bergamota` or `tangerina`, `lava roupas` or `sabão em pó`.
4. Add `--department`. Run `treichel departments` for the names.
5. If the product is still missing, tell the user and suggest the closest one that you found.

For a question about hundreds of products, download the catalogue and filter it with `jq`. A department takes seconds to minutes. The full catalogue takes about ten minutes.

```bash
treichel catalog --department Hortifruti DIR
jq -r 'select(.available and .category == "Frutas") | [.sku, .package_price, .name] | @tsv' DIR/catalog.jsonl
```

If the store returns 401, 403 or 429, stop. Do not retry in a loop.

## Change the cart

```bash
treichel cart
treichel add 4442:2 6143
treichel set 4442:1
treichel remove 6143
```

- `add` adds to the quantity in the cart. `set` replaces it.
- Quantities count packages, not kilograms. SKU 6143 is a package of about 1.5 kg of bananas.
- If the user named the products or told you to choose, add them. If the user only asked for ideas, show the list first.
- Put all the SKUs in one `add` command.
- If a command exits with status 1, read the message. The store can lower a quantity or refuse a SKU. Tell the user which ones.
- If the message says that the cart changed at the same time or that its state is unknown, run `treichel cart` and compare it with the request. Do not repeat `add` before that, because it can add the products twice.

## Finish

1. When all the changes for the request are done, run `treichel open` once. It opens the cart page in the user's browser. Do not run it after a failed change or when the user only asked a question.
2. Reply with the products, the quantities, the prices and the cart total. Mention any substitution, and any product that was in the cart before.
3. If the page shows a different cart, the token is from an old cart. Give the user the steps in the next section.

## If there is no cart token

The user connects the cart once. Give the user these steps:

1. Open https://delivery.atacadotreichel.com.br and sign in.
2. Open the browser console and run `copy(JSON.parse(localStorage.orderform).id)`.
3. In a terminal, run `pbpaste | treichel login && pbcopy </dev/null`.

Do not ask the user to paste the token in the chat. If `treichel cart` later differs from the website, the website started a new cart, and the user must connect again. Search works without a token.
