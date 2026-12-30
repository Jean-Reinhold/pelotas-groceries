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
  Tool -->|fill| Carts[Carts in Chrome]
  You -->|check and pay| Carts
```

## The stores

Each store has its own adapter in [src/store](../src/store), because each shop runs on another platform. An adapter turns the products into one form: a price for one unit in the cart, the content of a pack, the barcode and the largest quantity.

- Treichel, Nicolini and Peruzzo have a full catalogue. The tool waits 0.75 seconds between requests to a store, and stops when a store refuses a request.
- Stok Center answers only to a browser, so the tool reads its catalogue in the Chrome window. The tool counts the price of one unit there, and not the discounts that start at 2 or 3 units.
- Guanabara publishes a list of its products without prices. Its search answers only to a browser, so the tool opens a visible Chrome window with its own profile. It forgets these prices after a day.

A catalogue can be a week old. `groceries refresh` reads only the chosen products again, so it takes seconds. The page and the comparison warn about a price that is older than a day.

## The search

The search finds typos, words that sound the same, joined words, short forms such as `HIG` and `BCO`, and sizes in any form. It adds products with the same barcode. The result is wide on purpose, and the agent decides.

Before the tool records a decision, [src/specs.rs](../src/specs.rs) compares the product with the list: the total amount, the meters per roll, and kinds such as ply, fat or lactose. A difference needs a reason, and the page shows it.

## The comparison

[src/optimize.rs](../src/optimize.rs) finds the cheapest split for every set of stores. It counts the delivery fee, the minimum order and free delivery from an amount. It goes through the list line by line and keeps only the cheapest way to each set of order amounts, so the result is exact. The tests compare it with brute force on 2,000 random lists.

Club prices count for the clubs that you are in. Many have a limit per customer, so the tool counts the units above it at the normal price. Stok Center refuses more units than an offer allows, so there the limit is the largest quantity. Guanabara gives its club prices to every customer online, also without a sign-in.

When a store does not tell its fee, the tool assumes the highest fee of the other stores and marks it. The real fee can change with the cart. After the tool fills a cart of Treichel, Nicolini, Peruzzo or Stok Center, it reads the fee again and tells you about a difference.

## The page

The page runs on your computer only and closes itself after 30 minutes without a visitor. It accepts changes only from itself, so another website cannot read your list or approve a plan.

An approval holds the exact orders. When a price, a product, a quantity or a fee changes, the approval ends.

## The carts

`groceries fill` reads the cart, changes only the approved products, reads the cart again, and compares every product. It reports a failure when something differs, and it never repeats a change by itself. At Guanabara it clicks the buttons of the shop, and reads the cart from your account when you are signed in. At Guanabara, Peruzzo and Stok Center it uses your sign-in, and takes from the shop only products, amounts, the delivery fee and time, and the ID of your address. It never saves or shows your name, your address or your contact details.

## The sign-ins

The tool has its own Chrome profile, and Chrome keeps your sign-ins there. `groceries login` can also copy a sign-in from another Chrome that programs can control. The copy goes from one Chrome to the other. The tool never prints it or writes it to another file.

- Peruzzo gives an access token for about a day. The tool renews it with the request that the page of the store uses. The sign-in lasts about 30 days, and then you sign in again.
- Guanabara gives one for 30 days, and its page renews it.
- Stok Center gives one without an end date.
- Treichel ties your profile and address to the cart. The tool keeps the number of that cart for up to 180 days. The store can start a new cart after an order, and then you sign in again.

The fee of Treichel depends on your postal code, and the fee of Nicolini on your neighbourhood. `groceries address` changes only these two. After you move, change the address in your accounts too, and run `groceries login` for each store.

## The model of the cart

[spec/Cart.tla](../spec/Cart.tla) models a fill at Treichel, whose store has no safe way to change a cart that somebody else changes at the same moment. TLC checks every order of events in small carts:

- Adding never changes another product.
- A run that changed another product never reports success.

```bash
TLA2TOOLS=/path/to/tla2tools.jar spec/check.sh
```

The script also checks three weaker designs and expects them to fail, so you can see that the model finds the bugs.

## Tests

```bash
cargo test
cargo test browser -- --ignored   # opens a Chrome window
scripts/check-private.sh
```

The last command fails when any version of a file, or a commit message, can contain an email address, a CPF or a mobile number. GitHub runs it on every push. Run it before a push, because a public repository keeps what you pushed.
