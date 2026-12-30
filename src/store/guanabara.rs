//! Supermercado Guanabara. The shop runs on Osuper and has two branches in Pelotas: Dom Pedro and D. Almeida.
//!
//! The public sitemap lists every product, but no prices. The search service answers only to a browser.

use super::{CatalogSource, LiveSource, Progress, SingleSource, url_part};
use crate::{
    browser::Browser,
    error::{Error, Result},
    http::Http,
    money::Money,
    product::{Product, StoreId, valid_ean},
    size::{Content, Unit},
};
use regex::Regex;
use serde::Deserialize;
use serde_json::json;
use std::{sync::LazyLock, time::Duration};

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

/// The search service of the shop answers only to a browser, so a visible Chrome window opens the search page.
pub struct GuanabaraLive<'a> {
    pub browser: &'a mut Browser,
    pub branch: StoreId,
}

#[derive(Deserialize)]
struct Answer {
    hits: Vec<Hit>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hit {
    id: String,
    name: String,
    brand_name: Option<String>,
    #[serde(default)]
    categories: Vec<String>,
    image: Option<String>,
    slug: String,
    sale_unit: Option<String>,
    pricing: Pricing,
    quantity: Quantity,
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
        // The shop quotes weighed goods per kilogram. One unit in the cart is the smallest weight.
        let weighed = self.sale_unit.as_deref() == Some("KG");
        let unit = self
            .quantity
            .min
            .filter(|min| weighed && *min > 0.0)
            .unwrap_or(1.0);
        let units = self
            .quantity
            .in_stock
            .unwrap_or(0.0)
            .min(self.quantity.max.unwrap_or(f64::MAX))
            / unit;
        if units < 1.0 || self.pricing.price <= 0.0 {
            return None;
        }
        let sale = self
            .pricing
            .promotional_price
            .filter(|sale| self.pricing.promotion && *sale > 0.0 && *sale < self.pricing.price);
        let url = format!("{HOST}/produtos/{}/{}", self.id, self.slug);
        let base = Product::new(branch, self.id, self.name, url);
        Some(Product {
            brand: self.brand_name,
            // "store1392:Mercearia > Leites"
            category: self
                .categories
                .iter()
                .max_by_key(|c| c.matches('>').count())
                .map(|c| {
                    c.split_once(':')
                        .map_or(c.as_str(), |(_, name)| name)
                        .to_string()
                }),
            price: Some(Money::from_reais(sale.unwrap_or(self.pricing.price))),
            list_price: sale.map(|_| Money::from_reais(self.pricing.price)),
            by_weight: weighed,
            content: if weighed {
                Some(Content::new(unit, Unit::Kilogram))
            } else {
                base.content
            },
            max_quantity: (units < 1000.0).then_some(units as u32),
            image: self.image,
            ..base
        })
    }
}

/// Chooses the branch in the same cookie as the branch window of the shop.
pub fn choose_branch(browser: &mut Browser, branch: StoreId) -> Result<()> {
    let shop = shop_id(branch);
    browser.call(
        "Network.setCookie",
        json!({"name": "st_97", "value": format!("%7B%22id%22%3A%22{shop}%22%2C%22userSelected%22%3Atrue%7D"),
            "domain": ".smguanabaraonline.com.br", "path": "/", "secure": true}),
    )?;
    Ok(())
}

pub fn shop_id(branch: StoreId) -> &'static str {
    match branch {
        StoreId::GuanabaraDAlmeida => "1392",
        _ => "229",
    }
}

impl LiveSource for GuanabaraLive<'_> {
    fn search(&mut self, query: &str) -> Result<Vec<Product>> {
        let shop = shop_id(self.branch);
        choose_branch(self.browser, self.branch)?;
        self.browser
            .go(&format!("{HOST}/busca/{}", url_part(query)))?;
        let wanted = format!("sense.osuper.com.br/97/{shop}/v2/search");
        let host = "Guanabara".to_string();
        match self
            .browser
            .response(|url| url.contains(&wanted), Duration::from_secs(20))?
        {
            Some((200, body)) => {
                let answer: Answer = serde_json::from_str(&body)
                    .map_err(|e| Error::data(format!("cannot read the Guanabara search: {e}")))?;
                Ok(answer
                    .hits
                    .into_iter()
                    .filter_map(|hit| hit.product(self.branch))
                    .collect())
            }
            Some((status @ (401 | 403 | 429), _)) => Err(Error::Refused { host, status }),
            Some((status, _)) => Err(Error::Status { host, status }),
            None => Err(Error::Network {
                host,
                reason: "no search result after 20 seconds".into(),
            }),
        }
    }
}

impl SingleSource for GuanabaraLive<'_> {
    /// The shop has no price for one product, so this searches for its name.
    fn read(&mut self, known: &Product) -> Result<Option<Product>> {
        let found = self.search(&known.name)?;
        Ok(found.into_iter().find(|product| product.sku == known.sku))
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

    #[test]
    fn reads_the_live_search() {
        let hit = |id: &str, unit: &str, price: f64, sale: &str, min: f64, stock: f64| {
            format!(
                r#"{{"id":"{id}","name":"BANANA PRATA KG","brandName":null,"categories":["store229:Hortifruti","store229:Hortifruti > Frutas"],
            "image":null,"slug":"banana","saleUnit":"{unit}","pricing":{{"price":{price},{sale}}},
            "quantity":{{"fraction":{min},"inStock":{stock},"max":999,"min":{min}}}}}"#
            )
        };
        let none = r#""promotion":false,"promotionalPrice":8.98"#;
        let body = format!(
            r#"{{"hits":[{},{},{},{}]}}"#,
            hit("1", "KG", 8.98, none, 0.1, 865.9),
            hit(
                "2",
                "UN",
                4.99,
                r#""promotion":true,"promotionalPrice":4.89"#,
                1.0,
                12.4
            ),
            hit("3", "UN", 4.99, none, 1.0, 0.0),
            hit("4", "KG", 29.9, none, 8.0, 211.4)
        );
        let answer: Answer = serde_json::from_str(&body).unwrap();
        let products: Vec<_> = answer
            .hits
            .into_iter()
            .filter_map(|h| h.product(StoreId::GuanabaraDomPedro))
            .collect();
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
                ("4", 2990, None, Some(26))
            ]
        );
        assert_eq!(products[0].content, Some(Content::new(0.1, Unit::Kilogram)));
        assert_eq!(products[0].category.as_deref(), Some("Hortifruti > Frutas"));
    }
}
