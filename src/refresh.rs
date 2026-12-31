//! Reads the prices of the chosen products again. A catalogue can be a week old, and a price changes in a day.

use crate::{
    db::Db,
    error::Result,
    money::Money,
    product::{Product, StoreId},
    store::SingleSource,
};
use std::collections::BTreeMap;

/// A chosen product with another price than before. None as the new price means that the store does not sell it now.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub name: String,
    pub before: Option<Money>,
    pub now: Option<Money>,
}

/// The products that the cart uses at a store, each one once.
pub fn chosen(db: &Db, store: StoreId) -> Result<Vec<Product>> {
    let mut products = BTreeMap::new();
    for mut line in db.lines()? {
        if let Some(product) = line
            .choices
            .remove(&store)
            .and_then(|choice| choice.product)
        {
            products.insert(product.sku.clone(), product);
        }
    }
    Ok(products.into_values().collect())
}

/// The same product without a price.
pub fn not_sold(known: &Product) -> Product {
    Product {
        price: None,
        list_price: None,
        club_price: None,
        club_limit: None,
        steps: Vec::new(),
        ..known.clone()
    }
}

/// Reads every chosen product of a store again and saves it. Returns the products whose price changed.
/// After an error, the products that it read before the error are up to date.
pub fn refresh(db: &Db, store: StoreId, source: &dyn SingleSource) -> Result<Vec<Change>> {
    let mut changes = Vec::new();
    for known in chosen(db, store)? {
        let mut product = source.read(&known)?.unwrap_or_else(|| not_sold(&known));
        db.update_product(&mut product)?;
        if (product.price, product.club_price) != (known.price, known.club_price) {
            changes.push(Change {
                name: product.name,
                before: known.price,
                now: product.price,
            });
        }
    }
    Ok(changes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;
    use std::cell::Cell;

    /// Sells the products in the list. Fails for a product that is called "broken".
    struct Store(Vec<(&'static str, i64)>, Cell<u32>);

    impl SingleSource for Store {
        fn read(&self, known: &Product) -> Result<Option<Product>> {
            self.1.set(self.1.get() + 1);
            if known.name == "broken" {
                return Err(Error::data("no answer"));
            }
            let found = self.0.iter().find(|(sku, _)| *sku == known.sku);
            Ok(found.map(|(_, price)| Product {
                price: Some(Money(*price)),
                ..known.clone()
            }))
        }
    }

    fn product(sku: &str, name: &str) -> Product {
        Product {
            price: Some(Money(500)),
            ..Product::new(StoreId::Nicolini, sku, name, "")
        }
    }

    #[test]
    fn updates_every_line_and_reports_only_changes() {
        let db = Db::in_memory().unwrap();
        for sku in ["1", "1", "2", "3"] {
            let line = db.add_line("leite", 1).unwrap();
            db.choose(line, StoreId::Nicolini, Some(&product(sku, sku)), 1, None)
                .unwrap();
            db.choose(line, StoreId::Peruzzo, None, 1, None).unwrap();
        }
        let store = Store(vec![("1", 450), ("2", 500)], Cell::new(0));
        let changes = refresh(&db, StoreId::Nicolini, &store).unwrap();
        let change = |name: &str, now| Change {
            name: name.into(),
            before: Some(Money(500)),
            now,
        };
        assert_eq!(changes, [change("1", Some(Money(450))), change("3", None)]);
        assert_eq!(store.1.get(), 3);

        let lines = db.lines().unwrap();
        let prices: Vec<_> = lines
            .iter()
            .map(|l| {
                l.choices[&StoreId::Nicolini]
                    .product
                    .as_ref()
                    .unwrap()
                    .price
            })
            .collect();
        assert_eq!(
            prices,
            [Some(Money(450)), Some(Money(450)), Some(Money(500)), None]
        );
        assert!(
            lines
                .iter()
                .all(|l| l.choices[&StoreId::Nicolini].read_at > 0)
        );
        assert_eq!(
            db.product(StoreId::Nicolini, "1").unwrap().unwrap().price,
            Some(Money(450))
        );
    }

    #[test]
    fn keeps_the_old_price_when_the_store_does_not_answer() {
        let db = Db::in_memory().unwrap();
        let line = db.add_line("leite", 1).unwrap();
        db.choose(
            line,
            StoreId::Nicolini,
            Some(&product("1", "broken")),
            1,
            None,
        )
        .unwrap();
        assert!(refresh(&db, StoreId::Nicolini, &Store(vec![], Cell::new(0))).is_err());
        let choice = &db.lines().unwrap()[0].choices[&StoreId::Nicolini];
        assert_eq!(choice.product.as_ref().unwrap().price, Some(Money(500)));
    }
}
