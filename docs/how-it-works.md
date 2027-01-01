# How it works

```mermaid
flowchart LR
  You -->|ask| Agent
  Agent -->|find, choose| Tool[groceries]
  Tool --> DB[(Local database)]
  Tool -->|catalogues, prices| Stores
  Tool --> Page[Local page]
  You -->|change, approve| Page
  Page -->|approval| Tool
  Tool -->|fill| Carts[Carts of the stores]
  You -->|check and pay| Carts
```

## The stores

Each platform has its own adapter in [src/store](../src/store). An adapter turns the products into one form: a price for one unit in the cart, the content of a pack, the barcode and the largest quantity.

- Treichel, Nicolini and Peruzzo have a full catalogue. The tool waits 0.75 seconds between requests to a store, and stops when a store refuses a request.
- Stok Center has a full catalogue too, but its service wants the token of a visitor or a customer. `groceries login stok-center` saves one.
- Guanabara and GB Mix publish a list of their products without prices. The tool searches that list, and then asks for the prices of the products that could fit. It forgets these prices after a day.

No store needs a browser for this. Chrome opens only when you sign in, and only when the saved cookie does not work.

A catalogue can be a week old. `groceries refresh` reads only the chosen products, the delivery fees and the first delivery times again, so it takes seconds. The page and the comparison warn about a price that is older than a day.

### Add a store

A shop on a platform that the tool knows needs no new adapter. GB Mix, for example, is one entry for the platform in [src/store/osuper.rs](../src/store/osuper.rs), one account in [src/setup.rs](../src/setup.rs), and its name in [src/product.rs](../src/product.rs). The compiler then names every place that still needs a decision about the store.

### Stores that are not here

Checked in December 2026, with the public postal code 96010-300:

| Store | Why |
|---|---|
| Carrefour | Every address, also of its API, answers a program with a captcha. The tool does not get around that |
| Krolow | No online shop. The website has only a link to WhatsApp |
| Atacadão | Its store in Pelotas answers that it cannot deliver there. It has only pickup |
| UniSuper | The online shop is for resellers |
| Zaffari, Bistek | No delivery to Pelotas |

## The search

The search finds typos, words that sound the same, joined words, short forms such as `HIG` and `BCO`, and sizes in any form. It adds products with the same barcode. The result is wide on purpose, and the agent decides.

Before the tool records a decision, [src/specs.rs](../src/specs.rs) compares the product with the list: the total amount, the meters per roll, and kinds such as ply, fat or lactose. A difference needs a reason, and the page shows it.

## The comparison

[src/optimize.rs](../src/optimize.rs) finds the cheapest split for every set of stores. It counts the delivery fee, the minimum order and free delivery from an amount. It goes through the list line by line and keeps only the cheapest way to each set of order amounts, so the result is exact. The tests compare it with brute force on random lists. A combination that costs no less than a part of it is not in the result, because one more order never makes the others arrive earlier.

Club prices count for the clubs that you are in. Many have a limit per customer, so the tool counts the units above it at the normal price. Stok Center also has lower prices from 2, 3 or 4 units on, and the tool counts them. Two lines with the same product count together, as they do in the cart. Stok Center refuses more units than an offer allows, so there the limit is the largest quantity. Guanabara gives its club prices to every customer online, also without a sign-in.

When a store does not tell its fee, the tool assumes the highest fee of the other stores and marks it. The real fee can change with the cart. After the tool fills a cart, it reads the fee again and tells you about a difference.

## The page

The page runs on your computer only and closes itself after 30 minutes without a visitor. It accepts changes only from itself, so another website cannot read your list or approve a plan.

An approval holds the exact orders. When a price, a product, a quantity or a fee changes, the approval ends for good, and the page says so.

## The carts

A click on **Ready, fill my cart** starts the fill. The tool reads the cart, changes only the approved products, reads the cart again, and compares every product. It reports a failure when something differs, and it never repeats a change by itself.

The tool remembers what it put into each cart, and for which lines of the list. A new plan takes these products out of the old carts first. It keeps what you put there, and what you changed on the website. When the products are gone from a cart, you paid or emptied it. No store tells which, so the page asks before any cart changes. [docs/workflow.md](workflow.md) has the state chart, and what can never happen.

It sends the same requests as the pages of the stores, without a browser. From your account it takes only products, amounts, the delivery fee and time, and the ID of your address. It never saves or shows your name, your address or your contact details.

| Store | Requests | Who you are | Change one product |
|---|---|---|---|
| Treichel | VTEX, `/api/checkout/pub/orderForm/ID` | The number of the cart | `POST /items` with the SKU, or `/items/update` with the line |
| Guanabara and GB Mix | Osuper, GraphQL, `/storefront/graphql` | `Authorization: Bearer`. Every request needs a `Versioning` header | `updateCartItem(storeId, productId, quantity)` |
| Nicolini | WooCommerce, `/wp-json/wc/store/v1/cart` | `Cart-Token` | `POST /add-item` or `/update-item` |
| Peruzzo | Mercafacil, GraphQL, `/api/new-web/graphql` | Cookies. Every request needs the `Origin` of the store | `addOrUpdateCartItem(data)` |
| Stok Center | VIPCommerce, `services.vipcommerce.com.br` | `authorization: Bearer` and `sessao-id` | `POST /carrinhos/atualizar_item/omnichannel` |

Osuper refuses a query for more than 10 products. Its search service blocks programs, so the tool does not use it.

When a cart is ready, the page has a link to it. The carts of Guanabara, GB Mix, Peruzzo and Stok Center belong to your account, so you see them on every device. The links of Treichel and Nicolini hold the number of the cart. Do not share them, because whoever has the link can open the cart.

## The sign-ins

A sign-in is a set of cookies. `groceries login` takes them from its own Chrome window, from another Chrome, or from you with `--cookie`. It keeps only the cookies that hold the sign-in, and then the API of the store tells whether they work. The tool saves them in `sessions.json` in its data folder. Only your user can read the file. The tool never prints a value from it, and sends it only to that store.

- Peruzzo gives an access token for about a day. The tool renews it by itself. The sign-in lasts about 30 days, and then you sign in again.
- Guanabara and GB Mix give one for 30 days, and the tool renews it.
- Stok Center gives one without an end date.
- Treichel ties your profile and address to the cart. The tool keeps the number of that cart for up to 180 days. The store can start a new cart after an order, and then you sign in again.

The fee of Treichel depends on your postal code, and the fee of Nicolini on your neighbourhood. `groceries address` changes only these two. After you move, change the address in your accounts too, and run `groceries login` for each store.
