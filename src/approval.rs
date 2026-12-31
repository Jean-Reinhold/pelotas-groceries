//! The user's go-ahead for one plan. Without it, the tool fills no cart.
//!
//! The approval holds the exact orders. When a price, a product or a fee changes, it is no longer valid.

use crate::{
    compare::{Comparison, Plan},
    db::{Db, from_json, now, to_json},
    error::{Error, Result},
    product::StoreId,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FillState {
    Filling,
    Done,
    Failed,
    /// The cart lost the products of the last fill. The user has to say whether the order is paid.
    Gone,
}

/// How far the tool is with the cart of one store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Fill {
    pub state: FillState,
    pub message: String,
}

fn stores(plan: &Plan) -> Vec<StoreId> {
    plan.orders.iter().map(|order| order.store).collect()
}

impl Comparison {
    pub fn plan_for(&self, wanted: &[StoreId]) -> Option<&Plan> {
        self.plans.iter().find(|plan| stores(plan) == wanted)
    }
}

impl Db {
    /// Approves the plan of these stores. The total must be the one that the user saw.
    pub fn approve(&self, wanted: &[StoreId], total: i64) -> Result<()> {
        let comparison = Comparison::load(self)?;
        let plan = comparison
            .plan_for(wanted)
            .filter(|plan| plan.total.0 == total);
        let plan = plan.ok_or_else(|| {
            Error::input("the prices changed since this page showed them. Look at the plan again")
        })?;
        let mut db = self.lock();
        let change = db.transaction()?;
        change.execute("DELETE FROM fill", [])?;
        change.execute(
            "INSERT OR REPLACE INTO approval (id, orders, at) VALUES (1, ?, ?)",
            params![to_json(&plan.orders)?, now()],
        )?;
        change.commit()?;
        Ok(())
    }

    pub fn revoke(&self) -> Result<()> {
        self.lock()
            .execute_batch("DELETE FROM approval; DELETE FROM fill;")?;
        Ok(())
    }

    /// The approved plan. When the list no longer gives exactly the same orders, the approval ends for good, so that
    /// an old click never fills a cart.
    pub fn approved(&self) -> Result<Option<Plan>> {
        let orders: Option<String> = self
            .lock()
            .query_row("SELECT orders FROM approval", [], |row| row.get(0))
            .optional()?;
        let Some(orders) = orders else {
            return Ok(None);
        };
        let plans = match Comparison::load(self) {
            Ok(comparison) => comparison.plans,
            // The list is empty.
            Err(Error::Input(_)) => Vec::new(),
            Err(error) => return Err(error),
        };
        for plan in plans {
            if to_json(&plan.orders)? == orders {
                return Ok(Some(plan));
            }
        }
        self.revoke()?;
        Ok(None)
    }

    /// Whether the user approved a plan with an order that no run has finished. A run also stops before the first order,
    /// when a cart of the last plan needs an answer of the user.
    pub fn waits_for_fill(&self) -> Result<bool> {
        let fills = self.fills()?;
        let is_over = |store| {
            let fill: Option<&Fill> = fills.get(&store);
            fill.is_some_and(|fill| matches!(fill.state, FillState::Done | FillState::Failed))
        };
        Ok(self
            .approved()?
            .is_some_and(|plan| !plan.orders.iter().all(|order| is_over(order.store))))
    }

    pub fn set_fill(&self, store: StoreId, state: FillState, message: &str) -> Result<()> {
        self.lock().execute(
            "INSERT OR REPLACE INTO fill (store, state, message) VALUES (?, ?, ?)",
            params![store.slug(), to_json(&state)?, message],
        )?;
        Ok(())
    }

    pub fn fills(&self) -> Result<BTreeMap<StoreId, Fill>> {
        let db = self.lock();
        let mut statement = db.prepare("SELECT store, state, message FROM fill")?;
        let mut rows = statement.query([])?;
        let mut fills = BTreeMap::new();
        while let Some(row) = rows.next()? {
            let (store, state): (String, String) = (row.get(0)?, row.get(1)?);
            fills.insert(
                store.parse().map_err(Error::Data)?,
                Fill {
                    state: from_json(&state)?,
                    message: row.get(2)?,
                },
            );
        }
        Ok(fills)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{money::Money, optimize::Delivery, product::Product};

    fn cart() -> (Db, i64) {
        let db = Db::in_memory().unwrap();
        let line = db.add_line("leite 1l", 6).unwrap();
        let milk = Product {
            price: Some(Money(500)),
            ..Product::new(StoreId::Nicolini, "1", "LEITE 1L", "")
        };
        db.choose(line, StoreId::Nicolini, Some(&milk), 6, None)
            .unwrap();
        db.set_delivery(
            StoreId::Nicolini,
            &Delivery {
                fee: Money(999),
                ..Delivery::default()
            },
        )
        .unwrap();
        (db, line)
    }

    #[test]
    fn approves_only_what_the_user_saw() {
        let (db, _) = cart();
        assert_eq!(db.approved().unwrap(), None);
        assert!(db.approve(&[StoreId::Nicolini], 3000).is_err());
        assert!(db.approve(&[StoreId::Peruzzo], 3999).is_err());
        db.approve(&[StoreId::Nicolini], 3999).unwrap();
        assert_eq!(db.approved().unwrap().unwrap().total, Money(3999));
        for (state, waits) in [
            (FillState::Filling, true),
            (FillState::Gone, true),
            (FillState::Failed, false),
            (FillState::Done, false),
        ] {
            db.set_fill(StoreId::Nicolini, state, "6 produtos").unwrap();
            assert_eq!(db.waits_for_fill().unwrap(), waits, "{state:?}");
        }
        assert_eq!(
            db.fills().unwrap()[&StoreId::Nicolini].state,
            FillState::Done
        );
        db.revoke().unwrap();
        assert_eq!(
            (db.approved().unwrap(), db.fills().unwrap().len()),
            (None, 0)
        );
    }

    #[test]
    fn a_change_of_the_cart_ends_the_approval() {
        let (db, line) = cart();
        db.approve(&[StoreId::Nicolini], 3999).unwrap();
        db.set_quantity(line, 7).unwrap();
        assert_eq!(db.approved().unwrap(), None);
        // Also when the order changes back, because the user has to see it first.
        db.set_quantity(line, 6).unwrap();
        assert_eq!(db.approved().unwrap(), None);
        db.approve(&[StoreId::Nicolini], 3999).unwrap();
        db.set_delivery(
            StoreId::Nicolini,
            &Delivery {
                fee: Money(1299),
                ..Delivery::default()
            },
        )
        .unwrap();
        assert_eq!(db.approved().unwrap(), None);
    }
}
