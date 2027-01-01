//! Nicolini runs on WooCommerce. It has no accounts here. Whoever has a token of a cart has the cart.

use super::{
    Answer, Cart, Request, Shelf, Shop, Site,
    products::{Offer, Product},
    token,
};
use groceries::product::StoreId;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const HOST: &str = "pelotas.supernicolini.com.br";
const PER_PAGE: usize = 6;

pub struct Nicolini {
    /// Every token that the shop gave, and its cart.
    tokens: BTreeMap<String, usize>,
}

pub fn site() -> Site {
    let tokens = BTreeMap::new();
    Site::new(&[HOST], &[StoreId::Nicolini], Nicolini { tokens })
}

impl Shop for Nicolini {
    fn answer(&mut self, shelves: &mut [Shelf], request: &Request) -> Option<Answer> {
        let shelf = &mut shelves[0];
        match (request.method.as_str(), &request.parts()[..]) {
            ("GET", ["loja", "page", page]) => shop_page(shelf, page.parse().ok()?),
            ("GET", ["produto", name]) => product_page(shelf, name),
            ("GET", ["carrinho"]) => {
                let nothing = Cart::default();
                let cart = self.tokens.get(request.value("session")?);
                let cart = cart.map_or(&nothing, |cart| &shelf.carts[*cart]);
                self.page(request, &[(shelf, cart)])
            }
            (method, ["wp-json", "wc", "store", "v1", "cart", action @ ..]) => {
                self.cart(shelf, method, action, request)
            }
            _ => None,
        }
    }

    fn cookies(&self) -> String {
        String::new()
    }

    /// The shop keeps a cart for two days, and then it does not know the token any more.
    fn expire(&mut self) {
        self.tokens.clear();
    }

    /// The cart belongs to a visitor, who does not get the club prices.
    fn total(&self, product: &Product, amount: i64) -> i64 {
        product.price * amount / 1000
    }
}

impl Nicolini {
    fn cart(
        &mut self,
        shelf: &mut Shelf,
        method: &str,
        action: &[&str],
        request: &Request,
    ) -> Option<Answer> {
        let sent = request.header("Cart-Token");
        let known = sent.and_then(|token| self.tokens.get(token).copied());
        let at = known.unwrap_or_else(|| {
            shelf.carts.push(Cart::default());
            shelf.carts.len() - 1
        });
        let refuse = |status: u16, reason: &str| {
            let answer = json!({"code": "woocommerce_rest_cart_error", "message": reason});
            Answer::json(status, answer)
        };
        let mut answer = match (method, action) {
            ("GET", []) => {
                // The tool also starts carts to ask for the fee, and it never reads those again.
                if known.is_some() {
                    shelf.open = at;
                }
                Answer::json(200, self.json(shelf, &shelf.carts[at]))
            }
            // Only the pages of the shop can change a cart without a token.
            ("POST", _) if sent.is_none() => refuse(401, "Missing the Nonce header"),
            ("POST", [action]) => match change(shelf, at, action, &request.json()?)? {
                Ok(()) => {
                    let status = if *action == "add-item" { 201 } else { 200 };
                    Answer::json(status, self.json(shelf, &shelf.carts[at]))
                }
                Err(reason) => refuse(400, &reason),
            },
            _ => return None,
        };
        // Every answer has a new token for the same cart. The old ones still work.
        let token = token();
        self.tokens.insert(token.clone(), at);
        answer.headers.push(("Cart-Token", token));
        Some(answer)
    }

    fn json(&self, shelf: &Shelf, cart: &Cart) -> Value {
        let item = |(sku, amount): &(String, i64)| {
            let product = shelf.product(sku)?;
            Some(json!({
                "key": key(sku), "id": sku.parse::<u64>().ok()?, "quantity": amount / 1000, "name": product.name,
                "totals": {"line_total": self.total(product, *amount).to_string(), "line_total_tax": "0"}
            }))
        };
        let items: Vec<Value> = cart.lines.iter().filter_map(item).collect();
        let rate = |name: &str, price: i64, method: &str| json!({"name": name, "price": price.to_string(), "method_id": method});
        let rates = json!([{"package_id": 0, "shipping_rates": [
            rate("BALSA . Valor entrega", shelf.fee + 300, "flat_rate"),
            rate("Bairro CENTRO. Valor entrega", shelf.fee, "flat_rate"),
            rate("TRÊS VENDAS . Valor entrega", shelf.fee + 200, "flat_rate"),
            rate("Retirar no Supermercado", 0, "local_pickup"),
        ]}]);
        // The shop knows no fee for an empty cart.
        let rates = if items.is_empty() { json!([]) } else { rates };
        json!({"items": items, "shipping_rates": rates})
    }
}

/// The key of a line is another text than the number of the product.
fn key(sku: &str) -> String {
    format!("{sku:0>32}")
}

/// Changes one line, or gives the reason of the shop. None for a request that the shop does not know.
fn change(shelf: &mut Shelf, at: usize, action: &str, body: &Value) -> Option<Result<(), String>> {
    let quantity = body["quantity"].as_i64();
    let key = body["key"].as_str().map(|key| key.trim_start_matches('0'));
    let (sku, quantity) = match action {
        "add-item" => (body["id"].as_u64()?.to_string(), quantity?),
        "update-item" => (key?.to_string(), quantity?),
        "remove-item" => (key?.to_string(), 0),
        _ => return None,
    };
    let Product { name, stock, .. } = shelf.product(&sku)?;
    let has = shelf.carts[at].amount(&sku) / 1000;
    // Adding counts from what the cart has.
    let now = if action == "add-item" {
        has + quantity
    } else {
        quantity
    };
    if quantity == 0 && action != "remove-item" {
        return Some(Err("The quantity must be at least 1".into()));
    }
    if has == 0 && action != "add-item" {
        return Some(Err("Cart item no longer exists".into()));
    }
    if now > *stock {
        return Some(Err(format!(
            "You cannot add that amount of &quot;{name}&quot; to the cart because there is not enough stock ({stock} remaining)."
        )));
    }
    shelf.carts[at].put(&sku, now * 1000);
    shelf.changes += 1;
    Some(Ok(()))
}

/// The address of a product ends with its barcode.
fn address(product: &Product) -> String {
    let name = product.ean.map_or(product.slug(), String::from);
    format!("https://{HOST}/produto/{name}/")
}

/// The number of the product and whether the shop has it.
fn classes(product: &Product) -> String {
    let stock = if product.stock > 0 {
        "instock"
    } else {
        "outofstock"
    };
    format!(
        "product type-product post-{} status-publish {stock}",
        product.sku
    )
}

/// "4,39"
fn reais(centavos: i64) -> String {
    format!("{},{:02}", centavos / 100, centavos % 100)
}

fn prices(product: &Product) -> String {
    let amount = |centavos: i64| {
        let price = reais(centavos);
        format!(
            "<span class='woocommerce-Price-amount amount'><bdi><span>&#82;&#36;</span>&nbsp;{price}</bdi></span>"
        )
    };
    match product.offer {
        Offer::Sale(before) => format!(
            "<del aria-hidden='true'>{}</del> <ins aria-hidden='true'>{}</ins>",
            amount(before),
            amount(product.price)
        ),
        _ => amount(product.price),
    }
}

fn club(product: &Product) -> String {
    let Offer::Club(price, limit) = product.offer else {
        return String::new();
    };
    let price = reais(price);
    format!(
        "<div style='background-image:url(/precoclube5.png?&TIME=75); height:40px;'><div style='margin-left: 80px;'> R$ {price} </div></div>\
         <div class='hide-for-medium'> Limite: {limit} </div>"
    )
}

fn card(product: &Product) -> String {
    let link = address(product);
    let image = product.image().unwrap_or_default();
    format!(
        "<div class='product-small col has-hover {}'>
          <div class='box-image'><a href='{link}'><img src='{image}' alt=''></a></div>
          <div class='title-wrapper'><p class='category uppercase'> {} </p>
          <p class='name'><a href='{link}' class='woocommerce-LoopProduct-link woocommerce-loop-product__link'>{}</a></p></div>
          <div class='price-wrapper'><span class='price'>{}</span>{}</div>
          <input type='number' class='input-text qty text' name='quantity' value='1' min='0' max='{}' step='1'>
        </div>",
        classes(product),
        product.department.to_uppercase(),
        product.name,
        prices(product),
        club(product),
        product.stock
    )
}

fn shop_page(shelf: &Shelf, page: usize) -> Option<Answer> {
    let mut pages = shelf.products.chunks(PER_PAGE);
    let last = pages.len();
    let cards: String = pages.nth(page.checked_sub(1)?)?.iter().map(card).collect();
    let number = |other: usize| match other == page {
        true => format!("<span class='page-number current'>{other}</span>"),
        false => format!("<a class='page-number' href='/loja/page/{other}/'>{other}</a>"),
    };
    let numbers: String = (1..=last).map(number).collect();
    Some(Answer::html(format!(
        "<html><body>{cards}<nav>{numbers}<a class='next page-number' href='/loja/'></a></nav></body></html>"
    )))
}

/// The page of a product also has cards of other products.
fn product_page(shelf: &Shelf, name: &str) -> Option<Answer> {
    let is_here = |product: &&Product| address(product).ends_with(&format!("/{name}/"));
    let product = shelf.products.iter().find(is_here)?;
    let related: String = shelf.products.iter().take(2).map(card).collect();
    Some(Answer::html(format!(
        "<html><body><div id='product-{}' class='{}'><h1>{}</h1>
        <div class='price-wrapper'><p class='price product-page-price'>{}</p>{}</div>
        <input type='number' name='quantity' value='1' min='1' max='{}'>
        <div class='related'>{related}</div></div></body></html>",
        product.sku,
        classes(product),
        product.name,
        prices(product),
        club(product),
        product.stock
    )))
}
