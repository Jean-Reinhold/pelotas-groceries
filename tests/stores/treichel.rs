//! Treichel runs on VTEX. Whoever knows the number of a cart has the cart.

use super::{
    Answer, Cart, Request, SECRET, Shelf, Shop, Site,
    products::{Offer, Product, decimal, reais, slug},
    secret,
};
use groceries::product::StoreId;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const HOST: &str = "delivery.atacadotreichel.com.br";
const SEARCH: &str = "/api/io/_v/api/intelligent-search/product_search/category-1/";

pub struct Treichel {
    /// The number of each cart, and its place on the shelf.
    carts: BTreeMap<String, usize>,
    /// The number of the cart with the profile of the customer.
    customer: String,
}

pub fn site() -> Site {
    let customer = secret();
    let carts = BTreeMap::from([(customer.clone(), 0)]);
    let shop = Treichel { carts, customer };
    Site::new(&[HOST], &[StoreId::Treichel], shop)
}

impl Treichel {
    /// Gives the number of a new cart of a visitor.
    fn start(&mut self, shelf: &mut Shelf) -> String {
        let id = secret();
        self.carts.insert(id.clone(), shelf.carts.len());
        shelf.carts.push(Cart::default());
        id
    }

    /// Gives the customer's cart another number.
    fn renumber(&mut self, cart: usize) {
        self.carts.retain(|_, known| *known != cart);
        self.customer = secret();
        self.carts.insert(self.customer.clone(), cart);
    }

    /// Changes the products of an order with ADD or UPDATE, which give None for a request that makes no sense.
    fn change(
        &self,
        shelf: &mut Shelf,
        id: &str,
        request: &Request,
        change: fn(&mut Shelf, &Value) -> Option<()>,
    ) -> Option<Answer> {
        shelf.open = *self.carts.get(id)?;
        for item in request.json()?["orderItems"].as_array()? {
            change(shelf, item)?;
            shelf.changes += 1;
        }
        Some(self.form(shelf, id))
    }

    fn form(&self, shelf: &Shelf, id: &str) -> Answer {
        let item = |(sku, amount): &(String, i64)| {
            let product = shelf.product(sku)?;
            let total = self.total(product, *amount);
            Some(json!({
                "id": sku, "name": product.name, "quantity": amount / 1000, "seller": "1", "isGift": false,
                "sellingPrice": self.total(product, 1000), "priceDefinition": {"total": total}
            }))
        };
        let items: Vec<Value> = shelf.carts[self.carts[id]]
            .lines
            .iter()
            .filter_map(item)
            .collect();
        let profile = (id == self.customer).then(|| json!({"firstName": SECRET}));
        Answer::json(
            200,
            json!({"orderFormId": id, "clientProfileData": profile, "items": items}),
        )
    }
}

impl Shop for Treichel {
    fn answer(&mut self, shelves: &mut [Shelf], request: &Request) -> Option<Answer> {
        let shelf = &mut shelves[0];
        if let Some(department) = request.path.strip_prefix(SEARCH) {
            return search(shelf, department.trim_end_matches('/'), request);
        }
        match (request.method.as_str(), &request.parts()[..]) {
            ("GET", ["api", "catalog_system", "pub", "category", "tree", "1"]) => {
                let department = |name: &str| json!({"name": name, "url": format!("https://{HOST}/{}", slug(name))});
                let tree = shelf.departments().into_iter().map(department);
                Some(Answer::json(200, tree.collect()))
            }
            ("GET", ["api", "catalog_system", "pub", "products", "search"]) => {
                let sku = request.value("fq")?.strip_prefix("skuId:")?;
                let link = format!("https://{HOST}");
                let found = shelf.product(sku).map(|product| listing(product, &link));
                Some(Answer::json(206, found.into_iter().collect()))
            }
            ("GET", ["api", "checkout", "pub", "orderForm", id @ ..]) if id.len() <= 1 => {
                // Without a number that the store knows, somebody gets a new cart.
                let id = match id.first().filter(|id| self.carts.contains_key(**id)) {
                    Some(id) => id.to_string(),
                    None => self.start(shelf),
                };
                shelf.open = self.carts[&id];
                Some(self.form(shelf, &id))
            }
            ("POST", ["api", "checkout", "pub", "orderForm", id, "items"]) => {
                self.change(shelf, id, request, add)
            }
            ("POST", ["api", "checkout", "pub", "orderForm", id, "items", "update"]) => {
                self.change(shelf, id, request, update)
            }
            ("POST", ["api", "checkout", "pub", "orderForms", "simulation"]) => {
                simulate(shelf, &request.json()?)
            }
            ("GET", ["checkout"]) => {
                let nothing = Cart::default();
                let cart = self.carts.get(request.value("orderFormId")?);
                let cart = cart.map_or(&nothing, |cart| &shelf.carts[*cart]);
                self.page(request, &[(shelf, cart)])
            }
            _ => None,
        }
    }

    fn cookies(&self) -> String {
        format!("checkout.vtex.com=__ofid={}", self.customer)
    }

    fn expire(&mut self) {
        self.renumber(self.carts[&self.customer]);
    }

    /// The cart cuts the fraction of a centavo from the price of weighed goods.
    fn total(&self, product: &Product, amount: i64) -> i64 {
        product.price * product.unit() / 1000 * (amount / 1000)
    }

    /// The store closes the cart with the order. The customer goes on with a new number.
    fn pay(&mut self, shelf: &mut Shelf) {
        shelf.cart().lines.clear();
        if self.carts[&self.customer] == shelf.open {
            self.renumber(shelf.open);
        } else {
            self.carts.retain(|_, cart| *cart != shelf.open);
        }
    }
}

/// One page of a department.
fn search(shelf: &Shelf, department: &str, request: &Request) -> Option<Answer> {
    if request.method != "GET" {
        return None;
    }
    let number = |name: &str| request.value(name)?.parse::<usize>().ok();
    let (count, page) = (number("count")?, number("page")?);
    let hides = request.value("hideUnavailableItems") == Some("true");
    let found: Vec<Value> = shelf
        .products
        .iter()
        .filter(|product| slug(product.department) == department)
        .filter(|product| product.stock > 0 || !hides)
        .map(|product| listing(product, ""))
        .collect();
    let mut pages = found.chunks(count.clamp(1, 100));
    let products = pages.nth(page.checked_sub(1)?).unwrap_or_default();
    Some(Answer::json(
        200,
        json!({"products": products, "recordsFiltered": found.len()}),
    ))
}

/// The search has short links, and the catalogue has full ones.
fn listing(product: &Product, link: &str) -> Value {
    let before = match product.offer {
        Offer::Sale(before) => before,
        _ => product.price,
    };
    // The store quotes weighed goods per kilogram, and then it does not give the price of a pack.
    let pack = product.weight.is_none().then(|| reais(product.price));
    let offer = json!({
        "Price": reais(product.price), "ListPrice": reais(before), "FullSellingPrice": pack,
        "AvailableQuantity": product.stock, "IsAvailable": product.stock > 0
    });
    let image = product.image().map(|url| json!({"imageUrl": url}));
    json!({
        "productName": product.name, "brand": null, "link": format!("{link}/{}/p", product.slug()),
        "categories": [format!("/{}/", product.department)],
        "items": [{
            "itemId": product.sku, "nameComplete": product.name, "ean": product.ean.unwrap_or_default(),
            "measurementUnit": if product.weight.is_some() { "kg" } else { "un" },
            "unitMultiplier": decimal(product.unit()),
            "images": image.into_iter().collect::<Vec<_>>(),
            "sellers": [{"sellerId": "1", "sellerDefault": true, "commertialOffer": offer}]
        }]
    })
}

/// Adds a product, or keeps the larger quantity. The store never takes more than it has.
fn add(shelf: &mut Shelf, item: &Value) -> Option<()> {
    let (sku, quantity) = (item["id"].as_str()?, item["quantity"].as_i64()?);
    let stock = shelf.product(sku).filter(|_| item["seller"] == "1")?.stock;
    let cart = shelf.cart();
    let amount = cart.amount(sku).max(quantity * 1000).min(stock * 1000);
    cart.put(sku, amount);
    Some(())
}

/// Changes whatever product is on the line with this number.
fn update(shelf: &mut Shelf, item: &Value) -> Option<()> {
    let (line, quantity) = (item["index"].as_u64()?, item["quantity"].as_i64()?);
    let sku = shelf.cart().lines.get(line as usize)?.0.clone();
    let stock = shelf.product(&sku)?.stock;
    shelf.cart().put(&sku, quantity.min(stock) * 1000);
    Some(())
}

fn simulate(shelf: &Shelf, asked: &Value) -> Option<Answer> {
    let items = asked["items"]
        .as_array()
        .filter(|items| !items.is_empty())?;
    for item in items {
        shelf.product(item["id"].as_str()?)?;
        item["quantity"]
            .as_i64()
            .filter(|_| item["seller"] == "1")?;
    }
    if asked["country"] != "BRA" {
        return None;
    }
    let window = |end: &str, price: i64| json!({"endDateUtc": end, "price": price});
    let logistics = |item: usize| {
        // The store splits the fee over the products.
        let count = items.len() as i64;
        let rest = if item == 0 { shelf.fee % count } else { 0 };
        let services = json!([
            {"id": "Retirada", "price": 0, "deliveryChannel": "pickup-in-point"},
            {"id": "Entrega", "price": shelf.fee / count + rest, "deliveryChannel": "delivery", "availableDeliveryWindows": [
                window("2099-12-30T20:00:59+00:00", 500), window("2099-12-31T12:00:59+00:00", 0)]}
        ]);
        let delivers = asked["postalCode"] == "96010300";
        json!({"itemIndex": item, "slas": if delivers { services } else { json!([]) }})
    };
    let logistics: Vec<Value> = (0..items.len()).map(logistics).collect();
    Some(Answer::json(200, json!({"logisticsInfo": logistics})))
}
