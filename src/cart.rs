//! The cart that belongs to no store. Each line says what the user needs.

use crate::{
    db::Db,
    error::{Error, Result},
};
use rusqlite::params;
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Line {
    pub id: i64,
    /// What the user needs, in words: "leite integral 1l".
    pub name: String,
    pub quantity: u32,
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

    pub fn set_quantity(&self, line: i64, quantity: u32) -> Result<()> {
        check_quantity(quantity)?;
        let changed = self.lock().execute(
            "UPDATE line SET quantity = ? WHERE id = ?",
            params![quantity, line],
        )?;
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
        let mut statement = db.prepare("SELECT id, name, quantity FROM line ORDER BY id")?;
        let lines = statement.query_map([], |row| {
            Ok(Line {
                id: row.get(0)?,
                name: row.get(1)?,
                quantity: row.get(2)?,
            })
        })?;
        Ok(lines.collect::<std::result::Result<_, _>>()?)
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
        assert_eq!(
            db.lines().unwrap()[0],
            Line {
                id: milk,
                name: "leite integral 1l".into(),
                quantity: 12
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
}
