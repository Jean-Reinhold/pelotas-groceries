//! Supermercado Guanabara. The shop runs on Osuper and has two branches in Pelotas: Dom Pedro and D. Almeida.
//!
//! The public sitemap lists every product, but no prices. The service behind the pages gives the price of a product by its ID.

use super::{CatalogSource, Progress, SingleSource};
use crate::{
    carts,
    error::{Error, Result},
    http::{Http, Request},
    money::Money,
    product::{Product, StoreId, valid_ean},
    size::{Content, Unit},
};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::LazyLock;

const HOST: &str = "https://smguanabaraonline.com.br";

pub struct Guanabara<H> {
    pub http: H,
    pub branch: StoreId,
}

static ENTRY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"<loc>([^<]*/produtos/(\d+)/([^<]+))</loc>(?:[^<]|<changefreq>[^<]*</changefreq>|<priority>[^<]*</priority>)*(?:<image:image><image:loc>([^<]+))?")
        .expect("the pattern is valid")
});
/// Many image names contain the barcode: ".../90549997-7891000329665.jpg".
static BARCODE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(\d{13})\b").expect("the pattern is valid"));

fn parse_sitemap(xml: &str, branch: StoreId) -> Vec<Product> {
    ENTRY
        .captures_iter(xml)
        .map(|entry| {
            let image = entry.get(4).map(|m| m.as_str());
            Product {
                ean: image
                    .and_then(|image| BARCODE.captures(image.rsplit('/').next()?))
                    .and_then(|c| valid_ean(&c[1])),
                image: image.map(str::to_string),
                ..Product::new(branch, &entry[2], entry[3].replace('-', " "), &entry[1])
            }
        })
        .collect()
}

impl<H: Http> CatalogSource for Guanabara<H> {
    fn catalog(&self, _: Progress) -> Result<Vec<Product>> {
        let products = parse_sitemap(
            &self.http.read(&format!("{HOST}/sitemap.xml"))?.body,
            self.branch,
        );
        if products.is_empty() {
            return Err(Error::data(
                "the Guanabara sitemap has no products that this tool can read",
            ));
        }
        Ok(products)
    }
}

const SERVICE: &str = "https://api.smguanabaraonline.com.br/storefront/graphql";
/// The service has an error for every request without this header.
const VERSION: (&str, &str) = ("Versioning", "Apollo Client Frontend Production SP72");

/// Sends one query. TOKEN is the sign-in of a customer. The answer can have errors beside the data.
pub fn ask(http: &impl Http, token: Option<&str>, query: &str, variables: Value) -> Result<Value> {
    let customer = token.map(|token| format!("Bearer {token}"));
    let mut headers = vec![VERSION];
    headers.extend(customer.as_deref().map(|text| ("Authorization", text)));
    carts::ask(
        http,
        &Request {
            headers: &headers,
            ..Request::post(
                SERVICE,
                json!({"query": query, "variables": variables}).to_string(),
            )
        },
    )
}

/// What the tool reads of one product.
const FIELDS: &str = "id name slug saleUnit brand { name } image { thumborized(width: 400, height: 400, fitIn: true) }
    pricing(storeId: $storeId) { price promotion promotionalPrice }
    quantity(storeId: $storeId) { inStock min max }
    selectedPromotion(storeId: $storeId) { promotionPrice minQuantity maxQuantity promotion { type personaId } }";
/// The service refuses a query for more products than this.
const BATCH: usize = 10;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hit {
    id: String,
    name: String,
    brand: Option<Brand>,
    image: Option<Image>,
    slug: String,
    sale_unit: Option<String>,
    pricing: Option<Pricing>,
    quantity: Option<Quantity>,
    selected_promotion: Option<Offer>,
}

#[derive(Deserialize)]
struct Brand {
    name: String,
}

#[derive(Deserialize)]
struct Image {
    thumborized: Option<String>,
}

/// The best offer that the shop has for a product.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Offer {
    promotion_price: Option<f64>,
    min_quantity: Option<f64>,
    /// The largest amount per customer at this price.
    max_quantity: Option<f64>,
    promotion: Option<Promotion>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Promotion {
    r#type: Option<String>,
    /// The group of customers that gets the offer. None means everybody.
    persona_id: Option<String>,
}

/// The group "Clube". The shop gives its offers to every customer online.
const CLUB: &str = "457";

impl Offer {
    /// The price of one unit. None for an offer that needs several units, such as "3 for 2", or another group.
    fn price(&self) -> Option<f64> {
        let simple = self.min_quantity.is_none_or(|min| min <= 1.0)
            && self.promotion.as_ref().is_some_and(|promotion| {
                promotion.r#type.as_deref() == Some("REGULAR")
                    && promotion
                        .persona_id
                        .as_deref()
                        .is_none_or(|group| group == CLUB)
            });
        self.promotion_price.filter(|price| simple && *price > 0.0)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pricing {
    price: f64,
    #[serde(default)]
    promotion: bool,
    promotional_price: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Quantity {
    min: Option<f64>,
    max: Option<f64>,
    in_stock: Option<f64>,
}

impl Hit {
    /// Returns None when the branch cannot sell one unit.
    fn product(self, branch: StoreId) -> Option<Product> {
        let (pricing, quantity) = (self.pricing?, self.quantity?);
        // The shop quotes weighed goods per kilogram. One unit in the cart is the smallest weight.
        let weighed = self.sale_unit.as_deref() == Some("KG");
        let unit = quantity
            .min
            .filter(|min| weighed && *min > 0.0)
            .unwrap_or(1.0);
        let units = quantity
            .in_stock
            .unwrap_or(0.0)
            .min(quantity.max.unwrap_or(f64::MAX))
            / unit;
        if units < 1.0 || pricing.price <= 0.0 {
            return None;
        }
        let sale = pricing
            .promotional_price
            .filter(|sale| pricing.promotion && *sale > 0.0 && *sale < pricing.price);
        let normal = Money::from_reais(sale.unwrap_or(pricing.price));
        let offer = self.selected_promotion.as_ref();
        let club = offer
            .and_then(Offer::price)
            .map(Money::from_reais)
            .filter(|club| *club < normal);
        let limit = offer
            .and_then(|offer| offer.max_quantity)
            .filter(|_| club.is_some());
        let url = format!("{HOST}/produtos/{}/{}", self.id, self.slug);
        let base = Product::new(
            branch,
            self.id,
            self.name.split_whitespace().collect::<Vec<_>>().join(" "),
            url,
        );
        Some(Product {
            brand: self.brand.map(|brand| brand.name),
            price: Some(normal),
            club_price: club,
            // A limit in kilograms becomes a number of units. The small number corrects 10 / 0.2.
            club_limit: limit.map(|limit| (limit / unit + 0.0001) as u32),
            list_price: sale.map(|_| Money::from_reais(pricing.price)),
            by_weight: weighed,
            content: if weighed {
                Some(Content::new(unit, Unit::Kilogram))
            } else {
                base.content
            },
            max_quantity: (units < 1000.0).then_some(units as u32),
            image: self.image.and_then(|image| image.thumborized),
            ..base
        })
    }
}

pub fn shop_id(branch: StoreId) -> &'static str {
    match branch {
        StoreId::GuanabaraDAlmeida => "1392",
        _ => "229",
    }
}

impl<H: Http> Guanabara<H> {
    /// Reads the present state of these products. Leaves out the ones that the branch does not sell now.
    pub fn prices(&self, skus: &[&str]) -> Result<Vec<Product>> {
        let mut products = Vec::new();
        for skus in skus.chunks(BATCH) {
            let names: String = (0..skus.len()).map(|i| format!(", $p{i}: ID!")).collect();
            let wanted: String = (0..skus.len())
                .map(|i| format!("p{i}: product(id: $p{i}, storeId: $storeId) {{ {FIELDS} }} "))
                .collect();
            let query = format!(
                "query Prices($storeId: ID!{names}) {{ publicViewer(storeId: $storeId) {{ id {wanted} }} }}"
            );
            let mut variables = json!({"storeId": shop_id(self.branch)});
            for (i, sku) in skus.iter().enumerate() {
                variables[format!("p{i}")] = json!(sku);
            }
            let mut answer = ask(&self.http, None, &query, variables)?;
            let viewer = answer["data"]["publicViewer"].take();
            if viewer.is_null() {
                let reason = answer["errors"][0]["message"].as_str();
                return Err(Error::data(format!(
                    "Guanabara gave no prices: {}",
                    reason.unwrap_or("no reason")
                )));
            }
            for i in 0..skus.len() {
                let hit: Option<Hit> = serde_json::from_value(viewer[format!("p{i}")].clone())
                    .map_err(|e| Error::data(format!("cannot read a Guanabara product: {e}")))?;
                products.extend(hit.and_then(|hit| hit.product(self.branch)));
            }
        }
        Ok(products)
    }
}

impl<H: Http> SingleSource for Guanabara<H> {
    fn read(&mut self, known: &Product) -> Result<Option<Product>> {
        Ok(self.prices(&[&known.sku])?.pop())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_products_of_the_sitemap() {
        let xml = "<url>\n <loc>https://smguanabaraonline.com.br/categorias</loc>\n <priority>1.0</priority>\n</url>
            <url>\n <loc>https://smguanabaraonline.com.br/produtos/2857074/chocolate-barra-nestle-suflair-duo-80g</loc>\n
              <changefreq>daily</changefreq>\n <priority>0.5</priority>\n
              <image:image><image:loc>https://img.example/800x0/https://s3.example/90549997-7891000329665.jpg</image:loc></image:image></url>
            <url>\n <loc>https://smguanabaraonline.com.br/produtos/12/arroz-alteza-tipo-1-5kg</loc>\n <changefreq>daily</changefreq></url>";
        let products = parse_sitemap(xml, StoreId::GuanabaraDomPedro);
        let [chocolate, rice] = &products[..] else {
            panic!("{} products", products.len())
        };
        assert_eq!(
            (chocolate.sku.as_str(), chocolate.name.as_str()),
            ("2857074", "chocolate barra nestle suflair duo 80g")
        );
        assert_eq!(chocolate.ean.as_deref(), Some("7891000329665"));
        assert_eq!(
            (rice.price, rice.ean.as_deref(), rice.image.as_deref()),
            (None, None, None)
        );
        assert_eq!(
            rice.url,
            "https://smguanabaraonline.com.br/produtos/12/arroz-alteza-tipo-1-5kg"
        );
    }

    fn hit(id: &str, unit: &str, price: &str, min: f64, stock: f64, offer: &str) -> String {
        format!(
            r#"{{"id":"{id}","name":"BANANA PRATA\r\nKG","brand":null,"image":{{"thumborized":"https://img.example/1.jpg"}},"slug":"banana",
            "saleUnit":"{unit}","pricing":{{{price}}},"quantity":{{"inStock":{stock},"max":999,"min":{min}}},"selectedPromotion":{offer}}}"#
        )
    }

    #[test]
    fn reads_the_prices_of_several_products() {
        struct Shop(String);
        impl Http for Shop {
            fn send(&self, request: &Request) -> Result<crate::http::Response> {
                assert!(request.headers.contains(&VERSION));
                let sent: Value = serde_json::from_str(request.json.as_ref().unwrap()).unwrap();
                assert_eq!(sent["variables"]["storeId"], "229");
                assert_eq!(sent["variables"]["p4"], "5");
                Ok(crate::http::Response {
                    status: 200,
                    headers: vec![],
                    body: self.0.clone(),
                })
            }
        }
        let none = r#""price":8.98,"promotion":false,"promotionalPrice":0"#;
        let sale = r#""price":4.99,"promotion":true,"promotionalPrice":4.89"#;
        let body = format!(
            r#"{{"data":{{"publicViewer":{{"id":"x","p0":{},"p1":{},"p2":{},"p3":{},"p4":null}}}}}}"#,
            hit("1", "KG", none, 0.1, 865.9, "null"),
            hit("2", "UN", sale, 1.0, 12.4, "null"),
            hit("3", "UN", none, 1.0, -0.7, "null"),
            hit("4", "KG", none, 8.0, 211.4, "null"),
        );
        let shop = |body: &str| Guanabara {
            http: Shop(body.into()),
            branch: StoreId::GuanabaraDomPedro,
        };
        let skus = ["1", "2", "3", "4", "5"];
        let products = shop(&body).prices(&skus).unwrap();
        let summary: Vec<_> = products
            .iter()
            .map(|p| {
                (
                    p.sku.as_str(),
                    p.price.unwrap().0,
                    p.list_price.map(|l| l.0),
                    p.max_quantity,
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                ("1", 898, None, None),
                ("2", 489, Some(499), Some(12)),
                ("4", 898, None, Some(26))
            ]
        );
        assert_eq!(products[0].content, Some(Content::new(0.1, Unit::Kilogram)));
        assert_eq!(products[0].name, "BANANA PRATA KG");
        let error = shop(r#"{"errors":[{"message":"busy"}]}"#).prices(&skus);
        assert!(error.unwrap_err().to_string().contains("busy"));
    }

    #[test]
    fn reads_the_club_price_and_its_limit() {
        let read = |unit: &str, min: f64, offer: &str| {
            let price = r#""price":9.98,"promotion":true,"promotionalPrice":7.99"#;
            let hit: Hit = serde_json::from_str(&hit("1", unit, price, min, 900.0, offer)).unwrap();
            let product = hit.product(StoreId::GuanabaraDAlmeida).unwrap();
            (
                product.price.unwrap().0,
                product.club_price.map(|price| price.0),
                product.club_limit,
            )
        };
        let club = r#"{"promotionPrice":6.99,"minQuantity":null,"maxQuantity":10,"promotion":{"type":"REGULAR","personaId":"457"}}"#;
        assert_eq!(read("KG", 0.2, club), (799, Some(699), Some(50)));
        assert_eq!(read("UN", 1.0, club), (799, Some(699), Some(10)));
        let no_limit = r#"{"promotionPrice":6.99,"minQuantity":null,"maxQuantity":null,"promotion":{"type":"REGULAR","personaId":null}}"#;
        assert_eq!(read("UN", 1.0, no_limit), (799, Some(699), None));
        // Offers for other customers, for several units, or without a lower price.
        for other in [
            "null",
            r#"{"promotionPrice":5.00,"maxQuantity":3,"promotion":{"type":"REGULAR","personaId":"12"}}"#,
            r#"{"promotionPrice":5.00,"minQuantity":3,"promotion":{"type":"REGULAR","personaId":"457"}}"#,
            r#"{"promotionPrice":5.00,"promotion":{"type":"PROGRESSIVE","personaId":"457"}}"#,
            r#"{"promotionPrice":7.99,"maxQuantity":3,"promotion":{"type":"REGULAR","personaId":"457"}}"#,
        ] {
            assert_eq!(read("UN", 1.0, other), (799, None, None), "{other}");
        }
    }
}
