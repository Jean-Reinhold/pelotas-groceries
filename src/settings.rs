//! What the tool knows about the user: the delivery address area, the club memberships, and the fees.

use crate::{
    carts::Area,
    db::{Db, from_json, now, to_json},
    error::{Error, Result},
    optimize::Delivery,
    product::StoreId,
};
use rusqlite::{OptionalExtension, params};
use std::collections::{BTreeMap, BTreeSet};

impl Db {
    fn setting(&self, name: &str) -> Result<Option<String>> {
        Ok(self
            .lock()
            .query_row("SELECT value FROM setting WHERE name = ?", [name], |row| {
                row.get(0)
            })
            .optional()?)
    }

    fn set_setting(&self, name: &str, value: &str) -> Result<()> {
        self.lock().execute(
            "INSERT OR REPLACE INTO setting (name, value) VALUES (?, ?)",
            [name, value],
        )?;
        Ok(())
    }

    /// The postal code as eight digits.
    pub fn cep(&self) -> Result<Option<String>> {
        self.setting("cep")
    }

    /// Saves the postal code. The fees belong to the old address, so they go away.
    pub fn set_cep(&self, cep: &str) -> Result<()> {
        let digits: String = cep.chars().filter(char::is_ascii_digit).collect();
        if digits.len() != 8
            || cep
                .chars()
                .any(|c| !c.is_ascii_digit() && !matches!(c, '-' | '.' | ' '))
        {
            return Err(Error::input(format!(
                "'{cep}' is not a CEP. Use a value such as 96010-300"
            )));
        }
        self.forget_delivery(StoreId::Treichel)?;
        self.set_setting("cep", &digits)
    }

    /// The neighbourhood. Nicolini sets its fee by this name.
    pub fn neighbourhood(&self) -> Result<Option<String>> {
        self.setting("neighbourhood")
    }

    pub fn set_neighbourhood(&self, name: &str) -> Result<()> {
        self.forget_delivery(StoreId::Nicolini)?;
        self.set_setting("neighbourhood", name.trim())
    }

    pub fn area(&self) -> Result<Area> {
        Ok(Area {
            cep: self.cep()?,
            neighbourhood: self.neighbourhood()?,
        })
    }

    /// The stores whose loyalty club the user is a member of.
    pub fn clubs(&self) -> Result<BTreeSet<StoreId>> {
        self.setting("clubs")?
            .map_or(Ok(BTreeSet::new()), |clubs| from_json(&clubs))
    }

    pub fn set_clubs(&self, clubs: &BTreeSet<StoreId>) -> Result<()> {
        self.set_setting("clubs", &to_json(clubs)?)
    }

    pub fn deliveries(&self) -> Result<BTreeMap<StoreId, Delivery>> {
        let db = self.lock();
        let mut statement = db.prepare("SELECT store, data FROM delivery")?;
        let mut rows = statement.query([])?;
        let mut deliveries = BTreeMap::new();
        while let Some(row) = rows.next()? {
            let store: String = row.get(0)?;
            deliveries.insert(
                store.parse().map_err(Error::Data)?,
                from_json(&row.get::<_, String>(1)?)?,
            );
        }
        Ok(deliveries)
    }

    pub fn set_delivery(&self, store: StoreId, delivery: &Delivery) -> Result<()> {
        self.lock().execute(
            "INSERT OR REPLACE INTO delivery (store, data, at) VALUES (?, ?, ?)",
            params![store.slug(), to_json(delivery)?, now()],
        )?;
        Ok(())
    }

    /// When the order of each store arrives at the latest, in the time of Pelotas: "2026-12-31T12:00".
    /// Leaves out the times that are over, because they say nothing about the next order.
    pub fn arrivals(&self) -> Result<BTreeMap<StoreId, String>> {
        let db = self.lock();
        // Pelotas is three hours behind UTC all year.
        let mut statement = db.prepare(
            "SELECT store, until FROM arrival WHERE until > strftime('%Y-%m-%dT%H:%M', 'now', '-3 hours')",
        )?;
        let mut rows = statement.query([])?;
        let mut arrivals = BTreeMap::new();
        while let Some(row) = rows.next()? {
            arrivals.insert(
                row.get::<_, String>(0)?.parse().map_err(Error::Data)?,
                row.get(1)?,
            );
        }
        Ok(arrivals)
    }

    /// Saves the arrival time. An empty text means unknown.
    pub fn set_arrival(&self, store: StoreId, until: &str) -> Result<()> {
        if until.is_empty() {
            self.lock()
                .execute("DELETE FROM arrival WHERE store = ?", [store.slug()])?;
            return Ok(());
        }
        let valid = until.len() == 16
            && until.bytes().zip(*b"0000-00-00T00:00").all(|(got, want)| {
                if want == b'0' {
                    got.is_ascii_digit()
                } else {
                    got == want
                }
            });
        if !valid {
            return Err(Error::input(format!(
                "'{until}' is not a time such as 2026-12-31T12:00"
            )));
        }
        self.lock().execute(
            "INSERT OR REPLACE INTO arrival (store, until) VALUES (?, ?)",
            [store.slug(), until],
        )?;
        Ok(())
    }

    /// Forgets what the store charged for an old area. The other stores use the address of the account.
    fn forget_delivery(&self, store: StoreId) -> Result<()> {
        let db = self.lock();
        db.execute("DELETE FROM delivery WHERE store = ?", [store.slug()])?;
        db.execute("DELETE FROM arrival WHERE store = ?", [store.slug()])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::money::Money;

    #[test]
    fn keeps_the_address_area_and_the_clubs() {
        let db = Db::in_memory().unwrap();
        assert_eq!(
            (db.cep().unwrap(), db.clubs().unwrap()),
            (None, BTreeSet::new())
        );
        db.set_cep("96010-300").unwrap();
        assert_eq!(db.cep().unwrap().as_deref(), Some("96010300"));
        for wrong in ["9601", "96010-3000", "rua 96010300", ""] {
            assert!(db.set_cep(wrong).is_err(), "{wrong}");
        }
        let clubs = [StoreId::Nicolini, StoreId::Peruzzo].into();
        db.set_clubs(&clubs).unwrap();
        assert_eq!(db.clubs().unwrap(), clubs);
    }

    #[test]
    fn forgets_only_the_fee_that_depends_on_the_old_area() {
        let db = Db::in_memory().unwrap();
        let fee = Delivery {
            fee: Money(990),
            minimum: Money(20000),
            free_from: None,
            assumed: false,
        };
        db.set_delivery(StoreId::Treichel, &fee).unwrap();
        assert_eq!(db.deliveries().unwrap(), [(StoreId::Treichel, fee)].into());
        db.set_delivery(StoreId::Nicolini, &fee).unwrap();
        db.set_delivery(StoreId::StokCenter, &fee).unwrap();
        db.set_neighbourhood("Centro").unwrap();
        assert_eq!(
            db.deliveries().unwrap(),
            [(StoreId::Treichel, fee), (StoreId::StokCenter, fee)].into()
        );
        db.set_cep("96010-300").unwrap();
        assert_eq!(
            db.deliveries().unwrap(),
            [(StoreId::StokCenter, fee)].into()
        );
    }

    #[test]
    fn keeps_valid_arrival_times_for_the_current_address() {
        let db = Db::in_memory().unwrap();
        for wrong in [
            "tomorrow",
            "2026-12-31",
            "2026-12-31 12:00",
            "2026-12-31T12:0x",
        ] {
            assert!(db.set_arrival(StoreId::Treichel, wrong).is_err(), "{wrong}");
        }
        let time = "2099-12-31T12:00";
        db.set_arrival(StoreId::Treichel, time).unwrap();
        assert_eq!(db.arrivals().unwrap()[&StoreId::Treichel], time);
        db.set_arrival(StoreId::Treichel, "").unwrap();
        assert!(db.arrivals().unwrap().is_empty());
        // Yesterday's window does not help today.
        db.set_arrival(StoreId::Treichel, "2026-12-30T12:00")
            .unwrap();
        assert!(db.arrivals().unwrap().is_empty());
        db.set_arrival(StoreId::Treichel, time).unwrap();
        db.set_cep("96010-300").unwrap();
        assert!(db.arrivals().unwrap().is_empty());
    }
}
