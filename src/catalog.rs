//! Searches the products of one store.

use crate::{product::Product, search::Index};

pub struct Catalog {
    pub products: Vec<Product>,
    index: Index,
}

pub struct Found<'a> {
    pub product: &'a Product,
    pub score: f64,
    pub has_all: bool,
}

impl Catalog {
    pub fn new(products: Vec<Product>) -> Catalog {
        let other: Vec<String> = products
            .iter()
            .map(|p| {
                [&p.brand, &p.category, &p.ean]
                    .into_iter()
                    .flatten()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect();
        let index = Index::new(
            products
                .iter()
                .zip(&other)
                .map(|(p, other)| (p.name.as_str(), other.as_str())),
        );
        Catalog { products, index }
    }

    pub fn search(&self, query: &str) -> impl Iterator<Item = Found<'_>> {
        self.index.search(query).into_iter().map(|hit| Found {
            product: &self.products[hit.product],
            score: hit.score,
            has_all: hit.has_all,
        })
    }

    pub fn get(&self, sku: &str) -> Option<&Product> {
        self.products.iter().find(|p| p.sku == sku)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::product::StoreId;

    #[test]
    fn searches_names_categories_and_barcodes() {
        let product = |sku: &str, name: &str, category: &str| Product {
            category: Some(category.into()),
            ean: (sku == "1").then(|| "7891000325858".into()),
            ..Product::new(StoreId::Nicolini, sku, name, "")
        };
        let catalog = Catalog::new(vec![
            product("1", "ELEGE INTEGRAL 1L", "LEITES"),
            product("2", "CAMIL 5KG", "ARROZ"),
        ]);
        let skus = |query: &str| {
            catalog
                .search(query)
                .map(|found| found.product.sku.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(skus("leite integral"), ["1"]);
        assert_eq!(skus("arroz"), ["2"]);
        assert_eq!(skus("7891000325858"), ["1"]);
        assert_eq!(catalog.get("2").unwrap().name, "CAMIL 5KG");
    }
}
