//! What the tool put into the carts of the stores, and for which lines of the list.
//!
//! A store knows only products and amounts. This memory tells the products of the tool from the ones that the user put
//! there. With it, a new plan takes the old one out of the carts, and nothing that the user paid is bought again.

use crate::{
    cart::set_quantity,
    compare::Order,
    db::{Db, from_json, to_json},
    error::{Error, Result},
    product::StoreId,
};
use rusqlite::{OptionalExtension, params};
use std::collections::{BTreeMap, BTreeSet};

/// One product of an order in the cart of a store. The amounts are in thousandths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    pub name: String,
    /// What the cart had before the tool used it.
    pub before: i64,
    /// What the cart had after the tool used it.
    pub amount: i64,
    /// The lines of the list that this product covers, and their quantity.
    pub lines: Vec<(i64, u32)>,
}

impl Db {
    /// The products of the tool in the cart of a store, by SKU.
    pub fn placed(&self, store: StoreId) -> Result<BTreeMap<String, Placed>> {
        let db = self.lock();
        let mut statement =
            db.prepare("SELECT sku, name, before, amount, lines FROM placed WHERE store = ?")?;
        let mut rows = statement.query([store.slug()])?;
        let mut placed = BTreeMap::new();
        while let Some(row) = rows.next()? {
            let product = Placed {
                name: row.get(1)?,
                before: row.get(2)?,
                amount: row.get(3)?,
                lines: from_json(&row.get::<_, String>(4)?)?,
            };
            placed.insert(row.get(0)?, product);
        }
        Ok(placed)
    }

    /// The stores whose carts have products of the tool.
    pub fn stores_with_placed(&self) -> Result<BTreeSet<StoreId>> {
        let db = self.lock();
        let mut statement = db.prepare("SELECT DISTINCT store FROM placed")?;
        let stores = statement.query_map([], |row| row.get::<_, String>(0))?;
        stores
            .map(|store| store?.parse().map_err(Error::Data))
            .collect()
    }

    pub fn place(&self, store: StoreId, sku: &str, placed: &Placed) -> Result<()> {
        self.lock().execute(
            "INSERT OR REPLACE INTO placed (store, sku, name, before, amount, lines) VALUES (?, ?, ?, ?, ?, ?)",
            params![store.slug(), sku, placed.name, placed.before, placed.amount, to_json(&placed.lines)?],
        )?;
        Ok(())
    }

    /// The tool is no longer responsible for this product.
    pub fn forget_placed(&self, store: StoreId, sku: &str) -> Result<()> {
        self.lock().execute(
            "DELETE FROM placed WHERE store = ? AND sku = ?",
            [store.slug(), sku],
        )?;
        Ok(())
    }

    /// The user emptied the cart and did not pay. The next fill starts as if the tool had never used it.
    pub fn forget_cart(&self, store: StoreId) -> Result<()> {
        let db = self.lock();
        db.execute("DELETE FROM placed WHERE store = ?", [store.slug()])?;
        db.execute("DELETE FROM fill WHERE store = ?", [store.slug()])?;
        Ok(())
    }

    /// The user paid for the cart of a store. What it had leaves the list. The approval of the other orders stays.
    pub fn paid(&self, store: StoreId) -> Result<()> {
        let placed = self.placed(store)?;
        if placed.is_empty() {
            return Err(Error::input(format!(
                "the tool put nothing into the cart of {store}"
            )));
        }
        let mut db = self.lock();
        let change = db.transaction()?;
        for (line, paid) in placed.values().flat_map(|product| &product.lines) {
            let quantity: Option<u32> = change
                .query_row("SELECT quantity FROM line WHERE id = ?", [line], |row| {
                    row.get(0)
                })
                .optional()?;
            match quantity {
                // The user asked for more after the fill, and still needs the rest.
                Some(quantity) if quantity > *paid => {
                    set_quantity(&change, *line, quantity - paid)?;
                }
                Some(_) => {
                    change.execute("DELETE FROM line WHERE id = ?", [line])?;
                }
                None => {}
            }
        }
        let orders: Option<String> = change
            .query_row("SELECT orders FROM approval", [], |row| row.get(0))
            .optional()?;
        if let Some(orders) = orders {
            let mut orders: Vec<Order> = from_json(&orders)?;
            orders.retain(|order| order.store != store);
            if orders.is_empty() {
                change.execute("DELETE FROM approval", [])?;
            } else {
                change.execute("UPDATE approval SET orders = ?", [to_json(&orders)?])?;
            }
        }
        for table in ["placed", "fill"] {
            change.execute(
                &format!("DELETE FROM {table} WHERE store = ?"),
                [store.slug()],
            )?;
        }
        change.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{approval::FillState, money::Money, product::Product};

    const NICOLINI: StoreId = StoreId::Nicolini;
    const PERUZZO: StoreId = StoreId::Peruzzo;

    /// A list with one line for each store, and an approved plan with an order at both.
    fn two_orders() -> (Db, [i64; 2]) {
        let db = Db::in_memory().unwrap();
        let lines = [NICOLINI, PERUZZO].map(|store| {
            let line = db.add_line("leite", 6).unwrap();
            let product = Product {
                price: Some(Money(500)),
                ..Product::new(store, "7", "LEITE", "")
            };
            db.choose(line, store, Some(&product), 6, None).unwrap();
            db.set_delivery(store, &Default::default()).unwrap();
            line
        });
        db.approve(&[NICOLINI, PERUZZO], 6000).unwrap();
        for (store, line) in [NICOLINI, PERUZZO].into_iter().zip(lines) {
            db.place(store, "7", &placed(&[(line, 6)])).unwrap();
            db.set_fill(store, FillState::Done, "").unwrap();
        }
        (db, lines)
    }

    fn placed(lines: &[(i64, u32)]) -> Placed {
        Placed {
            name: "LEITE".into(),
            before: 0,
            amount: 6000,
            lines: lines.to_vec(),
        }
    }

    #[test]
    fn a_paid_order_leaves_the_list_and_the_other_one_stays_approved() {
        let (db, [_, second]) = two_orders();
        db.paid(NICOLINI).unwrap();
        let ids = |db: &Db| db.lines().unwrap().iter().map(|l| l.id).collect::<Vec<_>>();
        assert_eq!(ids(&db), [second]);
        let plan = db.approved().unwrap().unwrap();
        assert_eq!((plan.orders.len(), plan.orders[0].store), (1, PERUZZO));
        assert_eq!(db.fills().unwrap()[&PERUZZO].state, FillState::Done);
        assert_eq!(db.stores_with_placed().unwrap(), [PERUZZO].into());
        // Nobody can pay the same cart twice.
        assert!(db.paid(NICOLINI).is_err());
        db.paid(PERUZZO).unwrap();
        assert!(ids(&db).is_empty() && db.fills().unwrap().is_empty());
        assert_eq!(db.approved().unwrap(), None);
    }

    #[test]
    fn a_line_that_grew_after_the_fill_keeps_the_rest() {
        let (db, [first, _]) = two_orders();
        db.set_quantity(first, 10).unwrap();
        db.paid(NICOLINI).unwrap();
        let line = &db.lines().unwrap()[0];
        assert_eq!((line.id, line.quantity), (first, 4));
        assert_eq!(line.choices[&NICOLINI].packs, 4);
    }

    #[test]
    fn a_payment_of_last_week_does_not_touch_the_new_list() {
        let (db, _) = two_orders();
        db.clear_cart().unwrap();
        let new = db.add_line("leite", 6).unwrap();
        db.paid(NICOLINI).unwrap();
        assert_eq!(db.lines().unwrap()[0].id, new);
    }
}
