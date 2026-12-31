//! The cart that belongs to no store. Each line says what the user needs.

use crate::{
    db::{Db, from_json, now, to_json},
    error::{Error, Result},
    product::{Product, StoreId},
};
use rusqlite::{Transaction, params};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Line {
    pub id: i64,
    /// What the user needs, in words: "leite integral 1l".
    pub name: String,
    /// The name for the page, in the language of the user. The search needs the Portuguese name.
    pub label: Option<String>,
    pub quantity: u32,
    /// What the agent decided for each store. A store without an entry still needs a decision.
    pub choices: BTreeMap<StoreId, Choice>,
    /// The store where the user wants to buy this line, whatever it costs.
    pub pick: Option<StoreId>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Choice {
    /// How many units of the product cover the line. Two packs of 500 g can stand for one of 1 kg.
    pub packs: u32,
    /// None means that the agent found nothing suitable at this store.
    pub product: Option<Product>,
    /// When the tool read the price, in seconds since 1970.
    pub read_at: i64,
    /// Why the agent accepts a product that differs from the line.
    pub note: Option<String>,
}

/// The largest quantity of one line. More is a typing error.
const MAX_QUANTITY: u32 = 999;

fn check_quantity(quantity: u32) -> Result<()> {
    if (1..=MAX_QUANTITY).contains(&quantity) {
        Ok(())
    } else {
        Err(Error::input(format!(
            "the quantity must be 1 to {MAX_QUANTITY}"
        )))
    }
}

/// Returns how many lines changed.
pub(crate) fn set_quantity(change: &Transaction, line: i64, quantity: u32) -> Result<usize> {
    // The choices keep the share that the agent chose, rounded up: 2 packs for 1 become 6 packs for 3.
    change.execute(
        "UPDATE choice SET packs = max(1, min(?3, (for_packs * ?1 + for_quantity - 1) / for_quantity))
         WHERE line = ?2",
        params![quantity, line, MAX_QUANTITY],
    )?;
    Ok(change.execute(
        "UPDATE line SET quantity = ? WHERE id = ?",
        params![quantity, line],
    )?)
}

impl Db {
    pub fn add_line(&self, name: &str, quantity: u32) -> Result<i64> {
        check_quantity(quantity)?;
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            return Err(Error::input("a cart line needs a name"));
        }
        let db = self.lock();
        db.execute(
            "INSERT INTO line (name, quantity) VALUES (?, ?)",
            params![name, quantity],
        )?;
        Ok(db.last_insert_rowid())
    }

    pub fn set_label(&self, line: i64, label: &str) -> Result<()> {
        let changed = self.lock().execute(
            "UPDATE line SET label = ? WHERE id = ?",
            params![label.trim(), line],
        )?;
        found(line, changed)
    }

    pub fn set_quantity(&self, line: i64, quantity: u32) -> Result<()> {
        check_quantity(quantity)?;
        let mut db = self.lock();
        let change = db.transaction()?;
        let changed = set_quantity(&change, line, quantity)?;
        change.commit()?;
        found(line, changed)
    }

    pub fn remove_line(&self, line: i64) -> Result<()> {
        let changed = self
            .lock()
            .execute("DELETE FROM line WHERE id = ?", [line])?;
        found(line, changed)
    }

    pub fn clear_cart(&self) -> Result<()> {
        self.lock().execute("DELETE FROM line", [])?;
        Ok(())
    }

    pub fn lines(&self) -> Result<Vec<Line>> {
        let db = self.lock();
        let mut statement = db.prepare("SELECT id, name, quantity, label FROM line ORDER BY id")?;
        let lines = statement.query_map([], |row| {
            Ok(Line {
                id: row.get(0)?,
                name: row.get(1)?,
                quantity: row.get(2)?,
                label: row.get(3)?,
                choices: BTreeMap::new(),
                pick: None,
            })
        })?;
        let mut lines = lines.collect::<std::result::Result<Vec<_>, _>>()?;
        let mut statement = db.prepare("SELECT id, pick FROM line WHERE pick IS NOT NULL")?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let (id, store): (i64, String) = (row.get(0)?, row.get(1)?);
            if let Some(line) = lines.iter_mut().find(|line| line.id == id) {
                line.pick = Some(store.parse().map_err(Error::Data)?);
            }
        }
        let mut statement =
            db.prepare("SELECT line, store, packs, data, read_at, note FROM choice")?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let (id, store): (i64, String) = (row.get(0)?, row.get(1)?);
            let product = row
                .get::<_, Option<String>>(3)?
                .map(|data| from_json(&data))
                .transpose()?;
            let choice = Choice {
                packs: row.get(2)?,
                product,
                read_at: row.get(4)?,
                note: row.get(5)?,
            };
            if let Some(line) = lines.iter_mut().find(|line| line.id == id) {
                line.choices
                    .insert(store.parse().map_err(Error::Data)?, choice);
            }
        }
        Ok(lines)
    }

    /// Fixes the store of a line. None lets the optimizer decide again.
    pub fn pick(&self, line: i64, store: Option<StoreId>) -> Result<()> {
        let changed = self.lock().execute(
            "UPDATE line SET pick = ? WHERE id = ?",
            params![store.map(StoreId::slug), line],
        )?;
        found(line, changed)
    }

    /// Records the product that the agent chose for a line. None means that the store has nothing suitable.
    pub fn choose(
        &self,
        line: i64,
        store: StoreId,
        product: Option<&Product>,
        packs: u32,
        note: Option<&str>,
    ) -> Result<()> {
        check_quantity(packs)?;
        let read_at = product.map_or_else(now, |product| product.read_at);
        let data = product.map(to_json).transpose()?;
        let changed = self.lock().execute(
            "INSERT OR REPLACE INTO choice (line, store, packs, data, read_at, note, for_packs, for_quantity)
             SELECT id, ?1, ?2, ?3, ?4, ?5, ?2, quantity FROM line WHERE id = ?6",
            params![store.slug(), packs, data, read_at, note, line],
        )?;
        found(line, changed)
    }
}

fn found(line: i64, changed: usize) -> Result<()> {
    if changed == 0 {
        Err(Error::input(format!("the cart has no line {line}")))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_the_lines_of_the_cart() {
        let db = Db::in_memory().unwrap();
        let milk = db.add_line("  leite   integral 1l ", 6).unwrap();
        let rice = db.add_line("arroz 5kg", 1).unwrap();
        db.set_quantity(milk, 12).unwrap();
        db.set_label(milk, " Whole milk, 1 L ").unwrap();
        assert_eq!(
            db.lines().unwrap()[0],
            Line {
                id: milk,
                name: "leite integral 1l".into(),
                label: Some("Whole milk, 1 L".into()),
                quantity: 12,
                choices: BTreeMap::new(),
                pick: None,
            }
        );
        db.remove_line(milk).unwrap();
        assert_eq!(
            db.lines().unwrap().iter().map(|l| l.id).collect::<Vec<_>>(),
            [rice]
        );
        db.clear_cart().unwrap();
        assert_eq!(db.lines().unwrap(), []);
    }

    #[test]
    fn rejects_lines_that_make_no_sense() {
        let db = Db::in_memory().unwrap();
        assert!(db.add_line(" ", 1).is_err());
        assert!(db.add_line("leite", 0).is_err());
        assert!(db.add_line("leite", 1000).is_err());
        assert!(db.set_quantity(7, 1).is_err());
        assert!(db.remove_line(7).is_err());
    }

    #[test]
    fn keeps_one_choice_per_line_and_store() {
        let db = Db::in_memory().unwrap();
        let line = db.add_line("café 1kg", 1).unwrap();
        let coffee = Product::new(StoreId::Nicolini, "5", "CAFE MELITTA 500G", "");
        assert!(
            db.choose(99, StoreId::Nicolini, Some(&coffee), 2, None)
                .is_err()
        );
        assert!(
            db.choose(line, StoreId::Nicolini, Some(&coffee), 0, None)
                .is_err()
        );
        db.choose(line, StoreId::Nicolini, None, 1, None).unwrap();
        db.choose(line, StoreId::Nicolini, Some(&coffee), 2, None)
            .unwrap();
        db.choose(line, StoreId::Peruzzo, None, 1, None).unwrap();

        let choices = &db.lines().unwrap()[0].choices;
        assert_eq!(
            (
                choices[&StoreId::Nicolini].packs,
                choices[&StoreId::Nicolini].product.as_ref()
            ),
            (2, Some(&coffee))
        );
        assert_eq!(choices[&StoreId::Peruzzo].product, None);
        assert!(!choices.contains_key(&StoreId::Treichel));

        db.remove_line(line).unwrap();
        let left: i64 = db
            .lock()
            .query_row("SELECT count(*) FROM choice", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn a_new_quantity_changes_the_packs_of_that_line_only() {
        let db = Db::in_memory().unwrap();
        let (coffee, rice) = (
            db.add_line("café 1kg", 2).unwrap(),
            db.add_line("arroz", 1).unwrap(),
        );
        for line in [coffee, rice] {
            db.choose(line, StoreId::Nicolini, None, 3, None).unwrap();
        }
        let packs = || {
            db.lines()
                .unwrap()
                .iter()
                .map(|l| l.choices[&StoreId::Nicolini].packs)
                .collect::<Vec<_>>()
        };
        db.set_quantity(coffee, 4).unwrap();
        assert_eq!(packs(), [6, 3]);
        db.set_quantity(coffee, 1).unwrap();
        assert_eq!(packs(), [2, 3]);
    }

    #[test]
    fn a_quantity_that_goes_up_and_down_keeps_the_packs() {
        let db = Db::in_memory().unwrap();
        let line = db.add_line("sabonete", 4).unwrap();
        let pair = Product::new(StoreId::Nicolini, "5", "SABONETE C/2", "");
        db.choose(line, StoreId::Nicolini, Some(&pair), 2, None)
            .unwrap();
        let packs = |quantity| {
            db.set_quantity(line, quantity).unwrap();
            db.lines().unwrap()[0].choices[&StoreId::Nicolini].packs
        };
        assert_eq!([5, 4, 1, 999, 6, 4].map(packs), [3, 2, 1, 500, 3, 2]);
    }
}
