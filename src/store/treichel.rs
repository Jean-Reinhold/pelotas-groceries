//! Treichel Delivery, the shop of Atacado Treichel. The shop runs on VTEX.

use super::{CatalogSource, Progress, SingleSource};
use crate::{
    error::Result,
    http::Http,
    money::Money,
    product::{Product, StoreId, valid_ean},
    size::{Content, Unit},
};
use serde::Deserialize;

const HOST: &str = "https://delivery.atacadotreichel.com.br";
const PAGE_SIZE: u32 = 100;

pub struct Treichel<H> {
    pub http: H,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    products: Vec<Listing>,
    records_filtered: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listing {
    product_name: String,
    brand: Option<String>,
    link: String,
    #[serde(default)]
    categories: Vec<String>,
    items: Vec<Item>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    item_id: String,
    name_complete: Option<String>,
    ean: Option<String>,
    measurement_unit: Option<String>,
    unit_multiplier: Option<f64>,
    #[serde(default)]
    images: Vec<Image>,
    sellers: Vec<Seller>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Image {
    image_url: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Seller {
    #[serde(default)]
    seller_default: bool,
    #[serde(rename = "commertialOffer")]
    offer: Offer,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Offer {
    price: Option<f64>,
    list_price: Option<f64>,
    full_selling_price: Option<f64>,
    available_quantity: Option<f64>,
    is_available: Option<bool>,
}

impl Listing {
    /// Gives one product for each SKU that the store can sell now.
    fn products(self) -> Vec<Product> {
        // The longest path is the most exact category: "/Hortifruti/Legumes/Cebola/".
        let category = self
            .categories
            .iter()
            .max_by_key(|path| path.matches('/').count());
        let category = category.map(|path| path.trim_matches('/').replace('/', " > "));
        let url = if self.link.starts_with('/') {
            format!("{HOST}{}", self.link)
        } else {
            self.link
        };
        self.items
            .into_iter()
            .filter_map(|item| {
                let seller = item
                    .sellers
                    .iter()
                    .find(|s| s.seller_default)
                    .or(item.sellers.first())?;
                let offer = &seller.offer;
                let stock = offer.available_quantity.unwrap_or(0.0);
                if !offer.is_available.unwrap_or(stock > 0.0) {
                    return None;
                }
                let positive = |price: Option<f64>| price.filter(|p| *p > 0.0);
                // The store quotes weighed goods per kilogram, and its cart cuts the fraction of a centavo.
                let multiplier = item.unit_multiplier.unwrap_or(1.0);
                let package =
                    |price: f64| Money((price * multiplier * 100.0 + 0.0001).floor() as i64);
                let price = positive(offer.full_selling_price)
                    .map(Money::from_reais)
                    .or(positive(offer.price).map(package))?;
                let name = item.name_complete.as_deref().unwrap_or(&self.product_name);
                let base = Product::new(StoreId::Treichel, item.item_id, name, url.clone());
                let weighed = match item.measurement_unit.as_deref() {
                    Some("kg") => Some(Unit::Kilogram),
                    Some("l") => Some(Unit::Liter),
                    _ => None,
                }
                // The store lists some packs by weight by mistake, for example a pack of 24 paper rolls.
                .filter(|_| {
                    base.content
                        .is_none_or(|c| c.unit != Unit::Piece || c.amount() == 1.0)
                });
                Some(Product {
                    brand: self.brand.clone(),
                    category: category.clone(),
                    ean: item.ean.as_deref().and_then(valid_ean),
                    price: Some(price),
                    list_price: positive(offer.list_price)
                        .map(package)
                        .filter(|list| *list > price),
                    content: weighed
                        .map(|unit| Content::new(multiplier, unit))
                        .or(base.content),
                    max_quantity: (1.0..1000.0).contains(&stock).then_some(stock as u32),
                    image: item.images.into_iter().next().map(|image| image.image_url),
                    ..base
                })
            })
            .collect()
    }
}

#[derive(Deserialize)]
struct Department {
    name: String,
    url: String,
}

impl<H: Http> CatalogSource for Treichel<H> {
    fn catalog(&self, progress: Progress) -> Result<Vec<Product>> {
        let departments: Vec<Department> = self
            .http
            .read(&format!("{HOST}/api/catalog_system/pub/category/tree/1"))?
            .json()?;
        let mut products = Vec::new();
        for department in departments {
            let slug = department.url.rsplit('/').next().unwrap_or_default();
            let (mut page, mut last_page) = (1, 1);
            while page <= last_page {
                let found: Page = self
                    .http
                    .read(&format!(
                        "{HOST}/api/io/_v/api/intelligent-search/product_search/category-1/{slug}/\
                         ?query=&count={PAGE_SIZE}&page={page}&locale=pt-BR&hideUnavailableItems=true"
                    ))?
                    .json()?;
                last_page = found.records_filtered.div_ceil(PAGE_SIZE);
                products.extend(found.products.into_iter().flat_map(Listing::products));
                page += 1;
            }
            progress(&department.name);
        }
        Ok(products)
    }
}

impl<H: Http> SingleSource for Treichel<H> {
    fn read(&mut self, known: &Product) -> Result<Option<Product>> {
        let found: Vec<Listing> = self
            .http
            .read(&format!(
                "{HOST}/api/catalog_system/pub/products/search?fq=skuId:{}",
                known.sku
            ))?
            .json()?;
        let mut products = found.into_iter().flat_map(Listing::products);
        Ok(products.find(|product| product.sku == known.sku))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(item: &str) -> Vec<Product> {
        let json = format!(
            r#"{{"products":[{{"productName":"P","brand":"Flv","link":"/p","categories":["/Hortifruti/","/Hortifruti/Legumes/Cebola/"],
            "items":[{item}]}}],"recordsFiltered":1}}"#
        );
        serde_json::from_str::<Page>(&json)
            .unwrap()
            .products
            .into_iter()
            .flat_map(Listing::products)
            .collect()
    }

    fn item(name: &str, unit: &str, multiplier: f64, price: f64, stock: u32) -> String {
        format!(
            r#"{{"itemId":"7384","nameComplete":"{name}","ean":"","measurementUnit":"{unit}","unitMultiplier":{multiplier},"images":[],
            "sellers":[{{"sellerDefault":true,"commertialOffer":{{"Price":{price},"ListPrice":12.0,"FullSellingPrice":null,
            "AvailableQuantity":{stock},"IsAvailable":null}}}}]}}"#
        )
    }

    #[test]
    fn prices_weighed_goods_by_package() {
        let onion = &listing(&item(
            "Cebola Nacional Aprox. 300g 1 Unidade",
            "kg",
            0.3,
            9.79,
            10000,
        ))[0];
        assert_eq!(
            (onion.price, onion.list_price),
            (Some(Money(293)), Some(Money(360)))
        );
        assert_eq!(onion.content, Some(Content::new(0.3, Unit::Kilogram)));
        assert_eq!(
            onion.category.as_deref(),
            Some("Hortifruti > Legumes > Cebola")
        );
        assert_eq!(
            (onion.url.as_str(), onion.max_quantity, onion.ean.as_deref()),
            ("https://delivery.atacadotreichel.com.br/p", None, None)
        );
    }

    #[test]
    fn trusts_the_name_when_the_store_lists_a_pack_by_weight() {
        let paper = &listing(&item("Papel Higiênico Mili 24 Rolos", "kg", 1.0, 20.0, 50))[0];
        assert_eq!(paper.content, Some(Content::new(24.0, Unit::Piece)));
        assert_eq!(paper.max_quantity, Some(50));
    }

    #[test]
    fn drops_products_that_the_store_cannot_sell() {
        assert!(listing(&item("Leite 1l", "un", 1.0, 5.0, 0)).is_empty());
        assert!(listing(&item("Leite 1l", "un", 1.0, 0.0, 9)).is_empty());
    }

    #[test]
    fn reads_one_product_again() {
        struct Shop(&'static str);
        impl Http for Shop {
            fn send(&self, request: &crate::http::Request) -> Result<crate::http::Response> {
                assert!(request.url.ends_with("fq=skuId:12921"));
                Ok(crate::http::Response {
                    status: 206,
                    headers: vec![],
                    body: self.0.into(),
                })
            }
        }
        let known = Product::new(StoreId::Treichel, "12921", "Leite", "");
        let read = |body| Treichel { http: Shop(body) }.read(&known).unwrap();
        let milk = r#"[{"productName":"Leite Uht Tirol Integral 1l","brand":"Tirol","link":"https://delivery.atacadotreichel.com.br/leite/p",
            "categories":["/Frios/Leites/"],"items":[{"itemId":"12921","measurementUnit":"un","unitMultiplier":1.0,
            "sellers":[{"commertialOffer":{"Price":4.79,"ListPrice":4.79,"FullSellingPrice":4.79,"AvailableQuantity":99999,"IsAvailable":true}}]}]}]"#;
        assert_eq!(read(milk).unwrap().price, Some(Money(479)));
        assert_eq!(read("[]"), None);
    }
}
