//! The local copy of what each store sells.

use crate::{
    error::{Error, Result},
    product::{Product, StoreId},
    search::Index,
};
use std::{
    collections::HashSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// A catalogue is fresh for this long. Carts always use prices that the tool reads again.
pub const FRESH: Duration = Duration::from_secs(7 * 24 * 3600);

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

/// The folder with one JSONL file per store.
pub struct Catalogs {
    folder: PathBuf,
}

impl Catalogs {
    pub fn new(folder: impl Into<PathBuf>) -> Catalogs {
        Catalogs {
            folder: folder.into(),
        }
    }

    fn path(&self, store: StoreId) -> PathBuf {
        self.folder.join(format!("{}.jsonl", store.slug()))
    }

    /// The time since the last download, or None when there is no catalogue.
    pub fn age(&self, store: StoreId) -> Option<Duration> {
        let modified = fs::metadata(self.path(store)).ok()?.modified().ok()?;
        Some(
            SystemTime::now()
                .duration_since(modified)
                .unwrap_or_default(),
        )
    }

    /// Replaces the catalogue in one step. A failed write keeps the old one. Returns the number of products.
    pub fn save(&self, store: StoreId, products: &[Product]) -> Result<usize> {
        let mut seen = HashSet::new();
        let mut lines = Vec::new();
        for product in products.iter().filter(|p| seen.insert(p.sku.as_str())) {
            serde_json::to_writer(&mut lines, product).map_err(|e| Error::data(e.to_string()))?;
            lines.push(b'\n');
        }
        fs::create_dir_all(&self.folder)?;
        write_whole(&self.path(store), &lines)?;
        Ok(seen.len())
    }

    pub fn load(&self, store: StoreId) -> Result<Catalog> {
        let path = self.path(store);
        let text = fs::read_to_string(&path).map_err(|_| {
            Error::input(format!(
                "no catalogue for {store}. Run: mercados sync {}",
                store.slug()
            ))
        })?;
        let products = text
            .lines()
            .map(serde_json::from_str)
            .collect::<std::result::Result<_, _>>()
            .map_err(|e| Error::data(format!("cannot read {}: {e}", path.display())))?;
        Ok(Catalog::new(products))
    }
}

/// Writes a file so that readers see the old content or the new content, never a part.
pub fn write_whole(path: &Path, content: &[u8]) -> Result<()> {
    let part = path.with_extension(format!("part{}", std::process::id()));
    let written = fs::File::create(&part).and_then(|mut file| {
        file.write_all(content)?;
        file.sync_all()
    });
    if let Err(error) = written.and_then(|()| fs::rename(&part, path)) {
        let _ = fs::remove_file(&part);
        return Err(error.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{money::Money, size::Content};

    fn product(sku: &str, name: &str) -> Product {
        Product {
            store: StoreId::Nicolini,
            sku: sku.into(),
            name: name.into(),
            brand: None,
            category: Some("LEITES".into()),
            ean: Some("7891000325858".into()),
            price: Some(Money(489)),
            list_price: None,
            content: Content::from_name(name),
            max_quantity: None,
            url: String::new(),
            image: None,
        }
    }

    #[test]
    fn saves_each_product_once_and_finds_it_again() {
        let folder = std::env::temp_dir().join(format!("mercados-catalog-{}", std::process::id()));
        let catalogs = Catalogs::new(&folder);
        assert_eq!(catalogs.age(StoreId::Nicolini), None);
        assert!(
            catalogs
                .load(StoreId::Nicolini)
                .err()
                .unwrap()
                .to_string()
                .contains("mercados sync nicolini")
        );

        let milk = product("1", "LEITE ELEGE INTEGRAL 1L");
        let saved = catalogs.save(
            StoreId::Nicolini,
            &[milk.clone(), milk.clone(), product("2", "ARROZ CAMIL 5KG")],
        );
        assert_eq!(saved.unwrap(), 2);
        let catalog = catalogs.load(StoreId::Nicolini).unwrap();
        assert_eq!(catalog.get("1"), Some(&milk));
        assert_eq!(
            catalog.search("leite integral").next().unwrap().product,
            &milk
        );
        assert_eq!(catalog.search("7891000325858").count(), 2);
        assert!(catalogs.age(StoreId::Nicolini).unwrap() < FRESH);
        fs::remove_dir_all(folder).unwrap();
    }
}
