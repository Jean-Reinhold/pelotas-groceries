//! The local database: catalogues, the cart, the choices of the agent, and delivery fees.

use crate::{
    error::{Error, Result},
    product::{Product, StoreId},
    size::Content,
};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    fs::{self, File},
    path::Path,
    sync::{Mutex, MutexGuard},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// The database forgets the live prices of Guanabara after this time.
const LIVE_PRICE: Duration = Duration::from_secs(24 * 3600);

pub struct Db {
    connection: Mutex<Connection>,
}

/// Each entry brings the database one version further. Never change an entry, only add new ones.
const VERSIONS: [&str; 12] = [
    "
    CREATE TABLE product (
        store TEXT NOT NULL,
        sku TEXT NOT NULL,
        ean TEXT,
        data TEXT NOT NULL,
        PRIMARY KEY (store, sku)
    ) WITHOUT ROWID;
    CREATE INDEX product_ean ON product (ean) WHERE ean IS NOT NULL;
    CREATE TABLE sync (store TEXT PRIMARY KEY, at INTEGER NOT NULL) WITHOUT ROWID;
",
    "
    CREATE TABLE line (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL,
        quantity INTEGER NOT NULL
    );
",
    "
    CREATE TABLE choice (
        line INTEGER NOT NULL REFERENCES line (id) ON DELETE CASCADE,
        store TEXT NOT NULL,
        packs INTEGER NOT NULL,
        data TEXT,
        read_at INTEGER NOT NULL,
        PRIMARY KEY (line, store)
    ) WITHOUT ROWID;
",
    "
    CREATE TABLE setting (name TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
    CREATE TABLE delivery (store TEXT PRIMARY KEY, data TEXT NOT NULL, at INTEGER NOT NULL) WITHOUT ROWID;
",
    "
    ALTER TABLE choice ADD COLUMN note TEXT;
",
    "
    CREATE TABLE approval (id INTEGER PRIMARY KEY CHECK (id = 1), orders TEXT NOT NULL, at INTEGER NOT NULL);
    CREATE TABLE fill (store TEXT PRIMARY KEY, state TEXT NOT NULL, message TEXT NOT NULL) WITHOUT ROWID;
",
    // Amazon is no longer a store.
    "
    DELETE FROM product WHERE store = 'amazon';
    DELETE FROM choice WHERE store = 'amazon';
    DELETE FROM delivery WHERE store = 'amazon';
    DELETE FROM approval;
    DELETE FROM fill;
",
    "
    ALTER TABLE line ADD COLUMN label TEXT;
",
    "
    ALTER TABLE line ADD COLUMN pick TEXT;
",
    "
    CREATE TABLE arrival (store TEXT PRIMARY KEY, until TEXT NOT NULL) WITHOUT ROWID;
",
    // The agent chose for_packs packs for a quantity of for_quantity.
    "
    ALTER TABLE choice ADD COLUMN for_packs INTEGER NOT NULL DEFAULT 1;
    ALTER TABLE choice ADD COLUMN for_quantity INTEGER NOT NULL DEFAULT 1;
    UPDATE choice SET for_packs = packs, for_quantity = (SELECT line.quantity FROM line WHERE line.id = choice.line);
",
    // Amounts are in thousandths, as in the carts.
    "
    CREATE TABLE placed (
        store TEXT NOT NULL,
        sku TEXT NOT NULL,
        name TEXT NOT NULL,
        before INTEGER NOT NULL,
        amount INTEGER NOT NULL,
        lines TEXT NOT NULL,
        PRIMARY KEY (store, sku)
    ) WITHOUT ROWID;
",
];

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Error {
        Error::Data(format!("database: {error}"))
    }
}

/// Seconds since 1970.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

pub(crate) fn to_json(value: &impl serde::Serialize) -> Result<String> {
    serde_json::to_string(value).map_err(|e| Error::data(e.to_string()))
}

pub(crate) fn from_json<T: serde::de::DeserializeOwned>(text: &str) -> Result<T> {
    serde_json::from_str(text).map_err(|e| {
        Error::data(format!(
            "the database has an entry that this version cannot read: {e}"
        ))
    })
}

impl Db {
    pub fn open(path: &Path) -> Result<Db> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        // SQLite does not wait for another command that switches a new database to WAL at the same moment.
        let lock = File::create(path.with_extension("lock"))?;
        lock.lock()?;
        Db::prepare(Connection::open(path)?)
    }

    /// A database for tests. It disappears when it goes out of scope.
    pub fn in_memory() -> Result<Db> {
        Db::prepare(Connection::open_in_memory()?)
    }

    fn prepare(mut connection: Connection) -> Result<Db> {
        // The website and a command can use the database at the same time.
        connection.busy_timeout(Duration::from_secs(10))?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "foreign_keys", true)?;
        let change =
            connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let version: u32 = change.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        let latest = VERSIONS.len() as u32;
        if version > latest {
            return Err(Error::input(
                "a newer version of groceries wrote the database. Update groceries",
            ));
        }
        for step in &VERSIONS[version as usize..] {
            change.execute_batch(step)?;
        }
        change.pragma_update(None, "user_version", latest)?;
        change.commit()?;
        Ok(Db {
            connection: Mutex::new(connection),
        })
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Connection> {
        self.connection.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Replaces the catalogue of a store in one step. Returns the number of products.
    pub fn save_catalog(&self, store: StoreId, products: &[Product]) -> Result<usize> {
        let mut connection = self.lock();
        let change = connection.transaction()?;
        change.execute("DELETE FROM product WHERE store = ?", [store.slug()])?;
        let mut count = 0;
        {
            // A product can be on two pages or in two categories. The first one stays.
            let mut insert = change.prepare(
                "INSERT OR IGNORE INTO product (store, sku, ean, data) VALUES (?, ?, ?, ?)",
            )?;
            for product in products {
                let product = &Product {
                    read_at: now(),
                    ..product.clone()
                };
                count += insert.execute(params![
                    store.slug(),
                    product.sku,
                    product.ean,
                    to_json(product)?
                ])?;
            }
        }
        change.execute(
            "INSERT OR REPLACE INTO sync (store, at) VALUES (?, ?)",
            params![store.slug(), now()],
        )?;
        change.commit()?;
        Ok(count)
    }

    /// Adds products that a live search found, or updates them. Keeps a barcode that only the catalogue knows.
    pub fn save_live(&self, products: &mut [Product]) -> Result<()> {
        for product in &mut *products {
            product.read_at = now();
            if product.ean.is_none() {
                product.ean = self
                    .product(product.store, &product.sku)?
                    .and_then(|known| known.ean);
            }
        }
        let mut connection = self.lock();
        let change = connection.transaction()?;
        for product in products {
            change.execute(
                "INSERT OR REPLACE INTO product (store, sku, ean, data) VALUES (?, ?, ?, ?)",
                params![
                    product.store.slug(),
                    product.sku,
                    product.ean,
                    to_json(product)?
                ],
            )?;
        }
        change.commit()?;
        Ok(())
    }

    /// Saves the present price of one product in the catalogue and in every line that uses the product.
    pub fn update_product(&self, product: &mut Product) -> Result<()> {
        self.save_live(std::slice::from_mut(product))?;
        self.lock().execute(
            "UPDATE choice SET data = ?, read_at = ? WHERE store = ? AND json_extract(data, '$.sku') = ?",
            params![to_json(product)?, product.read_at, product.store.slug(), product.sku],
        )?;
        Ok(())
    }

    pub fn catalog(&self, store: StoreId) -> Result<Vec<Product>> {
        self.products("SELECT data FROM product WHERE store = ?", &[&store.slug()])
    }

    /// The same product at all stores.
    pub fn with_ean(&self, ean: &str) -> Result<Vec<Product>> {
        self.products(
            "SELECT data FROM product WHERE ean = ? ORDER BY store",
            &[&ean],
        )
    }

    pub fn product(&self, store: StoreId, sku: &str) -> Result<Option<Product>> {
        Ok(self
            .products(
                "SELECT data FROM product WHERE store = ? AND sku = ?",
                &[&store.slug(), &sku],
            )?
            .pop())
    }

    fn products(&self, query: &str, values: &[&dyn rusqlite::ToSql]) -> Result<Vec<Product>> {
        let connection = self.lock();
        let mut statement = connection.prepare_cached(query)?;
        let mut rows = statement.query(values)?;
        let mut products = Vec::new();
        let oldest = now() - LIVE_PRICE.as_secs() as i64;
        while let Some(row) = rows.next()? {
            let mut product: Product = from_json(
                row.get_ref(0)?
                    .as_str()
                    .map_err(|e| Error::data(e.to_string()))?,
            )?;
            if product.store.is_live() && product.read_at < oldest {
                (product.price, product.list_price, product.club_price) = (None, None, None);
                product.club_limit = None;
                product.steps.clear();
            }
            // A newer version can read more sizes. These two stores also give the size apart from the name.
            let has_size = matches!(product.store, StoreId::Treichel | StoreId::StokCenter);
            if !has_size && !product.by_weight {
                product.content = Content::from_name(&product.name);
            }
            products.push(product);
        }
        Ok(products)
    }

    pub fn count_products(&self, store: StoreId) -> Result<u32> {
        Ok(self.lock().query_row(
            "SELECT count(*) FROM product WHERE store = ?",
            [store.slug()],
            |row| row.get(0),
        )?)
    }

    /// The time since the last download, or None when there is no catalogue.
    pub fn catalog_age(&self, store: StoreId) -> Result<Option<Duration>> {
        let at: Option<i64> = self
            .lock()
            .query_row(
                "SELECT at FROM sync WHERE store = ?",
                [store.slug()],
                |row| row.get(0),
            )
            .optional()?;
        Ok(at.map(|at| Duration::from_secs((now() - at).max(0) as u64)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::money::Money;

    fn product(store: StoreId, sku: &str, name: &str) -> Product {
        Product {
            ean: Some("7891000325858".into()),
            price: Some(Money(489)),
            ..Product::new(store, sku, name, "")
        }
    }

    fn without_time(products: Vec<Product>) -> Vec<Product> {
        products
            .into_iter()
            .map(|p| Product { read_at: 0, ..p })
            .collect()
    }

    #[test]
    fn replaces_the_catalogue_of_one_store() {
        let db = Db::in_memory().unwrap();
        let milk = product(StoreId::Nicolini, "1", "LEITE ELEGE INTEGRAL 1L");
        assert_eq!(db.catalog_age(StoreId::Nicolini).unwrap(), None);
        db.save_catalog(StoreId::Peruzzo, &[product(StoreId::Peruzzo, "1", "LEITE")])
            .unwrap();
        db.save_catalog(StoreId::Nicolini, &[product(StoreId::Nicolini, "9", "OLD")])
            .unwrap();
        assert_eq!(
            db.save_catalog(StoreId::Nicolini, &[milk.clone(), milk.clone()])
                .unwrap(),
            1
        );

        assert_eq!(
            without_time(db.catalog(StoreId::Nicolini).unwrap()),
            std::slice::from_ref(&milk)
        );
        assert_eq!(
            db.product(StoreId::Nicolini, "1").unwrap().unwrap().name,
            milk.name
        );
        assert_eq!(db.product(StoreId::Nicolini, "9").unwrap(), None);
        assert_eq!(db.with_ean("7891000325858").unwrap().len(), 2);
        assert!(db.catalog_age(StoreId::Nicolini).unwrap().unwrap() < Duration::from_secs(5));
    }

    #[test]
    fn opens_an_existing_database_again() {
        let folder = std::env::temp_dir().join(format!("groceries-db-{}", std::process::id()));
        let path = folder.join("groceries.db");
        Db::open(&path)
            .unwrap()
            .save_catalog(StoreId::Peruzzo, &[product(StoreId::Peruzzo, "1", "LEITE")])
            .unwrap();
        assert_eq!(
            Db::open(&path)
                .unwrap()
                .catalog(StoreId::Peruzzo)
                .unwrap()
                .len(),
            1
        );
        Db::open(&path)
            .unwrap()
            .lock()
            .pragma_update(None, "user_version", 99)
            .unwrap();
        assert!(Db::open(&path).is_err());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_live_search_adds_the_price_and_keeps_the_barcode() {
        let db = Db::in_memory().unwrap();
        let store = StoreId::GuanabaraDomPedro;
        db.save_catalog(
            store,
            &[Product {
                price: None,
                ..product(store, "1", "leite")
            }],
        )
        .unwrap();
        db.save_live(&mut [
            Product {
                ean: None,
                ..product(store, "1", "LEITE")
            },
            product(store, "2", "NOVO"),
        ])
        .unwrap();
        let milk = db.product(store, "1").unwrap().unwrap();
        assert_eq!(
            (milk.name.as_str(), milk.price, milk.ean.as_deref()),
            ("LEITE", Some(Money(489)), Some("7891000325858"))
        );
        assert_eq!(db.catalog(store).unwrap().len(), 2);
    }

    #[test]
    fn old_live_prices_disappear_and_the_name_stays() {
        let db = Db::in_memory().unwrap();
        db.save_live(&mut [
            product(StoreId::GuanabaraDomPedro, "B1", "CAFE"),
            product(StoreId::Nicolini, "1", "CAFE"),
        ])
        .unwrap();
        let price = |store: StoreId, sku: &str| db.product(store, sku).unwrap().unwrap().price;
        assert_eq!(price(StoreId::GuanabaraDomPedro, "B1"), Some(Money(489)));
        let old = now() - LIVE_PRICE.as_secs() as i64 - 60;
        db.lock()
            .execute(
                "UPDATE product SET data = json_set(data, '$.read_at', ?)",
                [old],
            )
            .unwrap();
        assert_eq!(price(StoreId::GuanabaraDomPedro, "B1"), None);
        assert_eq!(price(StoreId::Nicolini, "1"), Some(Money(489)));
    }
}
