//! Peruzzo runs on Mercafacil: a Next.js website whose pages carry the products in their scripts, and a GraphQL service
//! for the cart of the customer.

use super::{
    Answer, Request, SECRET, Shelf, Shop, Site, graphql,
    products::{Offer, Product, decimal, reais, slug},
    token,
};
use groceries::product::StoreId;
use serde_json::{Value, json};

const HOST: &str = "www.compreperuzzo.com.br";
/// What the service calls the shop in Pelotas.
const STORE: &str = "3";
const ADDRESS: &str = "72";
const PER_PAGE: usize = 3;

pub struct Peruzzo {
    token: String,
    refresh: String,
}

pub fn site() -> Site {
    let shop = Peruzzo {
        token: token(),
        refresh: token(),
    };
    Site::new(&[HOST], &[StoreId::Peruzzo], shop)
}

impl Shop for Peruzzo {
    fn answer(&mut self, shelves: &mut [Shelf], request: &Request) -> Option<Answer> {
        let shelf = &mut shelves[0];
        match (request.method.as_str(), &request.parts()[..]) {
            ("GET", ["pelotas"]) => {
                let link = |(at, name): (usize, &str)| {
                    format!("<a href=\"/pelotas/{}-{at}\">{name}</a>", slug(name))
                };
                let links: String = (1..).zip(shelf.departments()).map(link).collect();
                let account = "<a href=\"/pelotas/conta/login\">Entrar</a>";
                Some(Answer::html(format!(
                    "<html><body>{account}{links}</body></html>"
                )))
            }
            ("GET", ["pelotas", "checkout", "carrinho"]) => {
                self.page(request, &[(shelf, &shelf.carts[shelf.open])])
            }
            ("GET", ["pelotas", "produto", "m", name]) => {
                let is_here = |product: &&Product| *name == link(product);
                let product = shelf.products.iter().find(is_here)?;
                // The page also shows another product.
                Some(products_page(&[&shelf.products[0], product], 1))
            }
            ("GET", ["pelotas", department]) => {
                let (_, at) = department.rsplit_once('-')?;
                let place = at.parse::<usize>().ok()?.checked_sub(1)?;
                let products = shelf.department(shelf.departments().get(place)?);
                let page = request.value("page")?.parse::<usize>().ok()?;
                let mut pages = products.chunks(PER_PAGE);
                let last = pages.len();
                Some(products_page(pages.nth(page.checked_sub(1)?)?, last))
            }
            ("POST", ["api", "new-web", action @ ..]) => {
                if request.header("Origin") != Some("https://www.compreperuzzo.com.br") {
                    return Some(Answer::empty(403));
                }
                match action {
                    ["session", "refresh"] => Some(self.renew(request)),
                    ["graphql"] => self.graphql(shelf, request),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn cookies(&self) -> String {
        let (token, refresh) = (&self.token, &self.refresh);
        format!("token={token}; refreshToken={refresh}; session_http_only={SECRET}")
    }

    fn expire(&mut self) {
        self.token = token();
    }
}

impl Peruzzo {
    fn renew(&mut self, request: &Request) -> Answer {
        if request.cookie("refreshToken") != Some(&self.refresh) {
            return Answer::empty(401);
        }
        self.token = token();
        let mut answer = Answer::json(200, json!({"success": true}));
        let cookie = format!(
            "token={}; Path=/; HttpOnly; Secure; SameSite=Lax",
            self.token
        );
        answer.headers.push(("Set-Cookie", cookie));
        answer
            .headers
            .push(("Set-Cookie", "visitor=1; Path=/".into()));
        answer
    }

    fn graphql(&self, shelf: &mut Shelf, request: &Request) -> Option<Answer> {
        let query = graphql::parse(&request.json()?)?;
        let [field] = &query.fields[..] else {
            return None;
        };
        let refuse = |message: &str| {
            let answer = json!({"data": {&field.key: null}, "errors": [{"message": message}]});
            Some(Answer::json(200, answer))
        };
        if request.cookie("token") != Some(&self.token) {
            return refuse("missing or old token");
        }
        let argument = |name: &str| field.arguments.get(name);
        let is_here = argument("storeId").is_some_and(|store| store == STORE);
        let value = match (query.is_mutation, field.name.as_str()) {
            (false, "cart(storeId)") if is_here => cart(shelf),
            (false, "me") => json!({"id": SECRET, "addresses": [
                {"id": "71", "main": false, "street": SECRET}, {"id": ADDRESS, "main": true, "street": SECRET}
            ]}),
            (false, "deliverySimulation(addressId, storeId)")
                if is_here && argument("addressId")? == ADDRESS =>
            {
                // Small orders cost more.
                let step = |from: f64, to: f64, price: i64| json!({"from": from, "to": to, "price": reais(price)});
                json!({"deliveries": [{
                    "id": "1", "minOrderPrice": 50, "minValueForFreeDelivery": 0, "standardPrice": 0,
                    "deliveryValues": [step(0.0, 49.99, shelf.fee + 1000), step(50.0, 999999.99, shelf.fee)]
                }]})
            }
            (true, "addOrUpdateCartItem(data)") => {
                let change = argument("data").filter(|change| change["storeId"] == STORE)?;
                let sku = change["productId"].as_str()?;
                let amount = (change["quantity"].as_f64()? * 1000.0).round() as i64;
                let product = shelf.product(sku);
                if !product.is_some_and(|product| product.can_sell(amount)) {
                    return refuse("Quantidade indisponível");
                }
                shelf.cart().put(sku, amount);
                shelf.changes += 1;
                json!({"cartItem": {"id": sku}})
            }
            _ => return None,
        };
        let value = graphql::select(&value, &field.fields)?;
        Some(Answer::json(200, json!({"data": {&field.key: value}})))
    }
}

fn cart(shelf: &Shelf) -> Value {
    let item = |(sku, amount): &(String, i64)| {
        // The price of one unit or kilogram, on average.
        let price = reais(shelf.product(sku)?.total(*amount)) / decimal(*amount);
        Some(json!({
            "id": sku, "quantity": decimal(*amount), "price": price, "product": {"id": sku}
        }))
    };
    let lines = &shelf.carts[shelf.open].lines;
    let items: Vec<Value> = lines.iter().filter_map(item).collect();
    json!({"id": "9", "quantityOfItems": items.len(), "deliveryAddress": null, "cartItems": items})
}

/// The end of the address of a product. It has another number than the cart uses.
fn link(product: &Product) -> String {
    format!("{}-9{}", product.slug(), product.sku)
}

fn item(product: &Product) -> Value {
    let (price, lower) = match product.offer {
        Offer::Sale(before) => (before, product.price),
        Offer::Club(club, _) => (product.price, club),
        _ => (product.price, 0),
    };
    let club = match product.offer {
        Offer::Club(_, limit) => {
            json!({"discount": 8, "minimunQuantity": null, "maximunQuantity": limit})
        }
        _ => Value::Null,
    };
    json!({
        "__typename": "EcommerceProduct", "id": product.sku, "modelId": format!("9{}", product.sku), "name": product.name,
        "slug": product.slug(), "image": product.image(), "price": reais(price), "priceWithDiscount": reais(lower),
        "initialWeight": product.weight.map(decimal), "department": product.department, "brand": null,
        "stock": decimal(product.stock * product.unit()), "limitSaleCart": null, "clubSale": club
    })
}

/// Next.js cuts the data of a page into several scripts, at any place.
fn products_page(products: &[&Product], last: usize) -> Answer {
    let entry =
        |product: &&Product| json!(["$", "$L105", null, {"product": item(product)}]).to_string();
    let entries: String = products.iter().map(entry).collect();
    let data: Vec<char> = (entries + &json!({"totalPages": last}).to_string())
        .chars()
        .collect();
    let script = |part: &[char]| {
        let part = Value::from(part.iter().collect::<String>());
        format!("<script>self.__next_f.push([1,{part}])</script>")
    };
    let (first, second) = data.split_at(data.len() / 2);
    let scripts = script(first) + &script(second);
    Answer::html(format!("<html><body>{scripts}</body></html>"))
}
