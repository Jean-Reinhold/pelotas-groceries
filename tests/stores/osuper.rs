//! Guanabara and GB Mix run on Osuper. A customer has one account for the shop, and one cart for each branch.

use super::{
    Answer, Request, SECRET, Shelf, Shop, Site,
    graphql::{self, Field},
    products::{Offer, Product, decimal, reais},
    secret,
};
use groceries::product::StoreId;
use serde_json::{Value, json};

pub struct Osuper {
    website: &'static str,
    /// What the service calls each branch, in the order of the shelves.
    branches: &'static [&'static str],
    /// The group of customers that gets the club prices.
    club: &'static str,
    access: String,
    refresh: String,
}

pub fn guanabara() -> Site {
    Site::new(
        &["smguanabaraonline.com.br", "api.smguanabaraonline.com.br"],
        &[StoreId::GuanabaraDomPedro, StoreId::GuanabaraDAlmeida],
        Osuper::new("smguanabaraonline.com.br", &["229", "1392"], "457"),
    )
}

pub fn gb_mix() -> Site {
    Site::new(
        &["gbmixonline.com.br", "api.gbmixonline.com.br"],
        &[StoreId::GbMix],
        Osuper::new("gbmixonline.com.br", &["1400"], "686"),
    )
}

const ADDRESS: &str = "81";
/// The service refuses a query for more products than this.
const BATCH: usize = 10;

/// The end of a token needs another form in a cookie.
fn token() -> String {
    format!("{}==", secret())
}

fn data(field: &Field, value: Value) -> Option<Answer> {
    Some(Answer::json(200, json!({"data": {&field.key: value}})))
}

fn refuse(status: u16, message: &str) -> Option<Answer> {
    let answer = json!({"data": null, "errors": [{"message": message}]});
    Some(Answer::json(status, answer))
}

/// Whether every part of a query asks for the same branch.
fn is_about(fields: &[Field], branch: &str) -> bool {
    fields.iter().all(|field| {
        let id = field.arguments.get("storeId");
        id.is_none_or(|id| id == branch) && is_about(&field.fields, branch)
    })
}

impl Osuper {
    fn new(website: &'static str, branches: &'static [&'static str], club: &'static str) -> Osuper {
        Osuper {
            website,
            branches,
            club,
            access: token(),
            refresh: token(),
        }
    }

    fn product(&self, product: &Product) -> Value {
        let (price, sale) = match product.offer {
            Offer::Sale(before) => (before, product.price),
            _ => (product.price, 0),
        };
        let club = match product.offer {
            Offer::Club(price, limit) => json!({
                "promotionPrice": reais(price), "minQuantity": null, "maxQuantity": limit,
                "promotion": {"type": "REGULAR", "personaId": self.club}
            }),
            _ => Value::Null,
        };
        let (unit, stock) = (product.unit(), product.stock * product.unit());
        let image = product
            .image()
            .map(|url| json!({"thumborized(fitIn, height, width)": url}));
        json!({
            "id": product.sku, "name": product.name, "slug": product.slug(), "brand": null, "image": image,
            "saleUnit": if product.weight.is_some() { "KG" } else { "UN" },
            "pricing(storeId)": {"price": reais(price), "promotion": sale > 0, "promotionalPrice": reais(sale)},
            "quantity(storeId)": {"inStock": decimal(stock), "min": decimal(unit), "max": 999},
            "selectedPromotion(storeId)": club
        })
    }

    fn sitemap(&self, shelf: &Shelf) -> Answer {
        let entry = |product: &Product| {
            let (sku, slug) = (&product.sku, product.slug());
            let image = product.picture.map_or(String::new(), |picture| {
                // The name of a picture has the barcode.
                let ean = product.ean.map_or(String::new(), |ean| format!("-{ean}"));
                let url = format!("https://pictures.example/{picture}{ean}.svg");
                format!("<image:image><image:loc>{url}</image:loc></image:image>")
            });
            format!(
                "<url>\n <loc>https://{}/produtos/{sku}/{slug}</loc>\n <changefreq>daily</changefreq>\n <priority>0.5</priority>\n {image}</url>\n",
                self.website
            )
        };
        let entries: String = shelf.products.iter().map(entry).collect();
        let start = format!(
            "<url>\n <loc>https://{}/categorias</loc>\n</url>\n",
            self.website
        );
        let map = format!("<urlset>\n{start}{entries}</urlset>");
        Answer::new(200, "application/xml", map)
    }

    /// What everybody can see: the products and the delivery times.
    fn public(&self, shelf: &Shelf, field: &Field) -> Option<Answer> {
        const PRODUCT: &str = "product(id, storeId)";
        let products = field.fields.iter().filter(|field| field.name == PRODUCT);
        if products.count() > BATCH {
            return refuse(400, "Query is too complex");
        }
        let viewer = graphql::answer(&field.fields, |field| {
            let argument = |name: &str| field.arguments.get(name)?.as_str();
            let value = match field.name.as_str() {
                "id" => json!("1"),
                PRODUCT => {
                    let product = shelf.product(argument("id")?);
                    product.map_or(Value::Null, |product| self.product(product))
                }
                "schedules(addressId, deliveryType, storeId)"
                    if argument("addressId")? == ADDRESS
                        && argument("deliveryType")? == "DELIVERY" =>
                {
                    json!([
                        {"date": "2099-12-30", "schedules": [{"endTime": "20:00", "disabled": true}]},
                        {"date": "2099-12-31", "schedules": [{"endTime": "15:00", "disabled": false}, {"endTime": "18:00", "disabled": false}]}
                    ])
                }
                _ => return None,
            };
            graphql::select(&value, &field.fields)
        });
        data(field, viewer?)
    }

    fn customer(&self, shelf: &Shelf, field: &Field) -> Option<Answer> {
        let line = |(at, (sku, amount)): (usize, &(String, i64))| {
            let total = shelf.product(sku).map(|product| product.total(*amount))?;
            Some(json!({
                "id": at.to_string(), "quantity": decimal(*amount), "total": reais(total), "product": {"id": sku}
            }))
        };
        let lines = shelf.carts[shelf.open].lines.iter().enumerate();
        let items: Vec<Value> = lines.filter_map(line).collect();
        let customer = json!({
            "id": SECRET,
            "defaultAddress": {"id": ADDRESS, "street": SECRET, "deliveryArea(storeId)": {
                "id": "3", "price": reais(shelf.fee),
                "minFreeDeliveryPerArea": {"active": false, "minOrderValueFreeDelivery": 400},
                "deliveryFeePerArea": {"active": false, "deliveryFee": 20}
            }},
            "customerCart(storeId)": {"id": "5", "items": items}
        });
        data(field, graphql::select(&customer, &field.fields)?)
    }

    fn change(&self, shelf: &mut Shelf, field: &Field) -> Option<Answer> {
        let sku = field.arguments.get("productId")?.as_str()?;
        let quantity = field.arguments.get("quantity")?.as_f64()?;
        let amount = (quantity * 1000.0).round() as i64;
        let product = shelf.product(sku);
        if !product.is_some_and(|product| product.can_sell(amount)) {
            return refuse(200, "Produto indisponível");
        }
        shelf.cart().put(sku, amount);
        shelf.changes += 1;
        data(field, graphql::select(&json!({"id": "5"}), &field.fields)?)
    }
}

impl Shop for Osuper {
    fn answer(&mut self, shelves: &mut [Shelf], request: &Request) -> Option<Answer> {
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/sitemap.xml") if request.host == self.website => {
                return Some(self.sitemap(&shelves[0]));
            }
            // The website shows the cart of one branch, and the customer changes the branch there.
            ("GET", "/") if request.host == self.website => {
                let carts = shelves
                    .iter()
                    .map(|shelf| (shelf, &shelf.carts[shelf.open]));
                return self.page(request, &carts.collect::<Vec<_>>());
            }
            ("POST", "/storefront/graphql") if request.host != self.website => {}
            _ => return None,
        }
        if request.header("Versioning").is_none() {
            return refuse(400, "Versioning header is missing");
        }
        let body = request.json()?;
        let query = graphql::parse(&body)?;
        let [field] = &query.fields[..] else {
            return None;
        };
        // A query that is the same for every branch does not have this variable.
        let mut branches = self.branches.iter();
        let branch = branches.position(|id| body["variables"]["storeId"] == *id);
        let branch = branch.unwrap_or_default();
        if !is_about(&query.fields, self.branches[branch]) {
            return None;
        }
        let shelf = &mut shelves[branch];
        let name = (query.is_mutation, field.name.as_str());
        let customer = format!("Bearer {}", self.access);
        let is_public = matches!(
            name,
            (false, "publicViewer(storeId)") | (true, "refreshSession(refreshToken)")
        );
        if request
            .header("Authorization")
            .map_or(!is_public, |token| token != customer)
        {
            return refuse(200, "Authentication required");
        }
        match name {
            (false, "publicViewer(storeId)") => self.public(shelf, field),
            (false, "customerViewer") => self.customer(shelf, field),
            (true, "updateCartItem(productId, quantity, storeId)") => self.change(shelf, field),
            (true, "refreshSession(refreshToken)") => {
                // Each of these tokens works only once.
                if field.arguments.get("refreshToken")? != self.refresh.as_str() {
                    return refuse(200, "Invalid refresh token");
                }
                (self.access, self.refresh) = (token(), token());
                let new = json!({"token": self.access, "refreshToken": self.refresh});
                data(field, graphql::select(&new, &field.fields)?)
            }
            _ => None,
        }
    }

    fn cookies(&self) -> String {
        format!("at={}; rt={}", self.access, self.refresh).replace("==", "%3D%3D")
    }

    fn expire(&mut self) {
        self.access = token();
    }
}
