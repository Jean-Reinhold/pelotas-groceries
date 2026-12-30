//! Supermercado Guanabara. The shop runs on Osuper and has two branches in Pelotas: Dom Pedro and D. Almeida.
//!
//! The public sitemap lists every product, but no prices. The search service answers only to a browser.

use super::{CatalogSource, Progress};
use crate::{
    error::{Error, Result},
    http::Http,
    product::{Product, StoreId, valid_ean},
};
use regex::Regex;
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
}
