//! Peruzzo Supermercados in Pelotas. The shop is a Next.js site by Mercafacil.
//!
//! The category pages carry the products as JSON inside their scripts.

use super::{CatalogSource, Progress, SingleSource};
use crate::{
    error::{Error, Result},
    http::Http,
    money::Money,
    product::{Product, StoreId},
    size::{Content, Unit},
};
use regex::Regex;
use serde::Deserialize;
use std::{collections::BTreeSet, sync::LazyLock};

/// Asks the store for a new access token, as its own page does. The access token lasts a day, and the sign-in a month.
pub const RENEW: &str = "fetch('/api/new-web/session/refresh', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: '{}'}).then(answer => answer.ok)";
const HOST: &str = "https://www.compreperuzzo.com.br";

pub struct Peruzzo<H> {
    pub http: H,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    id: String,
    model_id: String,
    name: String,
    slug: String,
    image: Option<String>,
    price: f64,
    price_with_discount: Option<f64>,
    /// The smallest weight in the cart, in kilograms. Only weighed goods have it.
    initial_weight: Option<f64>,
    department: Option<String>,
    brand: Option<String>,
    stock: Option<f64>,
    limit_sale_cart: Option<f64>,
    club_sale: Option<ClubSale>,
}

#[derive(Deserialize)]
struct ClubSale {
    // The store spells it like this.
    #[serde(rename = "maximunQuantity")]
    maximum: Option<f64>,
}

impl Item {
    /// Returns None when the product is out of stock.
    fn product(self) -> Option<Product> {
        // The store quotes weighed goods per kilogram. One unit in the cart is the smallest weight.
        let weight = self.initial_weight.filter(|w| *w > 0.0);
        let per_unit = weight.unwrap_or(1.0);
        let units = self
            .stock
            .map_or(f64::MAX, |stock| stock / per_unit)
            .min(self.limit_sale_cart.unwrap_or(f64::MAX));
        if units < 1.0 || self.price <= 0.0 {
            return None;
        }
        let sale = self
            .price_with_discount
            .filter(|sale| *sale > 0.0 && *sale < self.price)
            .map(Money::from_reais);
        let club = self.club_sale.is_some();
        let limit = self
            .club_sale
            .and_then(|club| club.maximum)
            .filter(|limit| *limit > 0.0);
        let full = Money::from_reais(self.price);
        let base = Product::new(
            StoreId::Peruzzo,
            self.id,
            self.name,
            format!("{HOST}/pelotas/produto/m/{}-{}", self.slug, self.model_id),
        );
        Some(Product {
            brand: self.brand,
            category: self.department,
            price: if club {
                Some(full)
            } else {
                sale.or(Some(full))
            },
            list_price: sale.filter(|_| !club).map(|_| full),
            club_price: sale.filter(|_| club),
            club_limit: limit.map(|limit| (limit / per_unit + 0.0001) as u32),
            by_weight: weight.is_some(),
            content: weight
                .map(|w| Content::new(w, Unit::Kilogram))
                .or(base.content),
            max_quantity: (units < 1000.0).then_some(units as u32),
            image: self.image,
            ..base
        })
    }
}

struct Page {
    products: Vec<Product>,
    last_page: u32,
}

static SCRIPT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"self\.__next_f\.push\(\[1,("(?:[^"\\]|\\.)*")\]\)"#)
        .expect("the pattern is valid")
});
static LAST_PAGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""totalPages":(\d+)"#).expect("the pattern is valid"));
static CATEGORY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"href="(/pelotas/[^"/]+-\d+)""#).expect("the pattern is valid"));

fn parse_page(html: &str) -> Result<Page> {
    const START: &str = r#""product":{"__typename":"EcommerceProduct""#;
    let data: String = SCRIPT
        .captures_iter(html)
        .filter_map(|script| serde_json::from_str::<String>(&script[1]).ok())
        .collect();
    let mut products = Vec::new();
    for (start, _) in data.match_indices(START) {
        let json = &data[start + r#""product":"#.len()..];
        let item = serde_json::Deserializer::from_str(json)
            .into_iter::<Item>()
            .next();
        let item = item.expect("the text starts with an object");
        products.extend(
            item.map_err(|e| Error::data(format!("cannot read a Peruzzo product: {e}")))?
                .product(),
        );
    }
    let last_page = LAST_PAGE
        .captures(&data)
        .and_then(|c| c[1].parse().ok())
        .unwrap_or(1);
    Ok(Page {
        products,
        last_page,
    })
}

impl<H: Http> CatalogSource for Peruzzo<H> {
    fn catalog(&self, progress: Progress) -> Result<Vec<Product>> {
        let home = self.http.read(&format!("{HOST}/pelotas"))?.body;
        let categories: BTreeSet<&str> = CATEGORY
            .captures_iter(&home)
            .filter_map(|c| c.get(1))
            .map(|m| m.as_str())
            .collect();
        if categories.is_empty() {
            return Err(Error::data(
                "the Peruzzo home page has no categories that this tool can read",
            ));
        }
        let mut products = Vec::new();
        for (i, category) in categories.iter().enumerate() {
            let (mut page, mut last_page) = (1, 1);
            while page <= last_page {
                let mut found = parse_page(
                    &self
                        .http
                        .read(&format!("{HOST}{category}?page={page}"))?
                        .body,
                )?;
                products.append(&mut found.products);
                last_page = last_page.max(found.last_page);
                page += 1;
            }
            progress(&format!("category {} of {}", i + 1, categories.len()));
        }
        Ok(products)
    }
}

impl<H: Http> SingleSource for Peruzzo<H> {
    fn read(&mut self, known: &Product) -> Result<Option<Product>> {
        let page = match self.http.read(&known.url) {
            Ok(page) => page.body,
            Err(Error::Status { status: 404, .. }) => return Ok(None),
            Err(error) => return Err(error),
        };
        let found = parse_page(&page)?.products;
        Ok(found.into_iter().find(|product| product.sku == known.sku))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(items: &[serde_json::Value]) -> String {
        let data = items
            .iter()
            .map(|item| format!(r#"["$","$L105",null,{{"product":{item}}}]"#))
            .collect::<String>();
        let (a, b) = (data.clone() + r#"{"totalPages":7}"#, String::new());
        format!(
            "<script>self.__next_f.push([1,{}])</script><script>self.__next_f.push([1,{}])</script>",
            serde_json::Value::from(a),
            serde_json::Value::from(b)
        )
    }

    fn item(
        id: &str,
        name: &str,
        price: f64,
        sale: f64,
        weight: Option<f64>,
        stock: f64,
        club: bool,
    ) -> serde_json::Value {
        // The store sends __typename first.
        serde_json::from_str::<serde_json::Value>(&format!(
            r#"{{"__typename":"EcommerceProduct","id":"{id}","modelId":"9","name":"{name}","slug":"s","image":null,"price":{price},
            "priceWithDiscount":{sale},"initialWeight":{},"department":"Mercearia Básica","brand":"Sadia","stock":{stock},"limitSaleCart":null,
            "clubSale":{}}}"#,
            weight.map_or("null".into(), |w| w.to_string()),
            if club { r#"{"discount":12,"minimunQuantity":null,"maximunQuantity":6}"# } else { "null" }
        ))
        .unwrap()
    }

    #[test]
    fn reads_products_from_the_page_scripts() {
        let html = page(&[
            item(
                "1",
                "FARINHA TRIGO MARIA INES T1 1KG",
                4.59,
                0.0,
                None,
                919.0,
                false,
            ),
            item("2", "LENTILHA TORDILHO 400G", 3.98, 3.49, None, 419.0, true),
            item("3", "MASSA ORQUIDEA 500G", 5.00, 4.00, None, 2000.0, false),
            item(
                "4",
                "FRUTI - BANANA PRATA KG",
                6.99,
                0.0,
                Some(0.5),
                993.0,
                false,
            ),
            item("5", "SEM ESTOQUE", 6.99, 0.0, None, 0.0, false),
        ]);
        let page = parse_page(&html).unwrap();
        assert_eq!(page.last_page, 7);
        let prices: Vec<_> = page
            .products
            .iter()
            .map(|p| (p.sku.as_str(), p.price, p.list_price, p.club_price))
            .collect();
        let money = |cents| Some(Money(cents));
        assert_eq!(
            prices,
            [
                ("1", money(459), None, None),
                ("2", money(398), None, money(349)),
                ("3", money(400), money(500), None),
                ("4", money(699), None, None),
            ]
        );
        assert_eq!(
            (page.products[1].club_limit, page.products[2].club_limit),
            (Some(6), None)
        );
        let banana = &page.products[3];
        assert_eq!(banana.content, Some(Content::new(0.5, Unit::Kilogram)));
        assert_eq!(banana.cost(Money(699), 2), Money(699));
        assert_eq!(
            page.products[0].url,
            "https://www.compreperuzzo.com.br/pelotas/produto/m/s-9"
        );
        assert_eq!(page.products[0].brand.as_deref(), Some("Sadia"));
        assert_eq!(
            (page.products[0].max_quantity, page.products[2].max_quantity),
            (Some(919), None)
        );
    }

    #[test]
    fn reads_one_product_again() {
        struct Shop(String);
        impl Http for Shop {
            fn send(&self, _: &crate::http::Request) -> Result<crate::http::Response> {
                Ok(crate::http::Response {
                    status: 200,
                    headers: vec![],
                    body: self.0.clone(),
                })
            }
        }
        let html = page(&[
            item("8", "OUTRO", 1.0, 0.0, None, 9.0, false),
            item("7", "LEITE", 4.99, 0.0, None, 9.0, false),
        ]);
        let read = |sku: &str| {
            Peruzzo {
                http: Shop(html.clone()),
            }
            .read(&Product::new(StoreId::Peruzzo, sku, "LEITE", ""))
            .unwrap()
        };
        assert_eq!(read("7").unwrap().price, Some(Money(499)));
        assert_eq!(read("6"), None);
    }
}
