//! Fills the carts of an approved plan. It never opens a checkout step.

use crate::{
    compare::Order,
    error::{Error, Result},
    money::Money,
    product::{Product, StoreId},
};
use serde::Deserialize;
use std::collections::BTreeMap;

/// One product that has to be in the cart. Stores count weighed goods in kilograms, so an amount is in thousandths.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub product: Product,
    pub packs: u32,
    pub total: Money,
}

impl Item {
    /// What one pack adds to the amount in the cart, when the store counts by weight.
    pub fn weight(&self) -> i64 {
        let weight = self.product.content.filter(|_| self.product.by_weight);
        weight.map_or(1000, |content| (content.micro / 1000) as i64)
    }
}

/// What the cart has of one product.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Held {
    pub amount: i64,
    pub total: Money,
}

pub type HeldItems = BTreeMap<String, Held>;

pub trait Cart {
    /// The amount of one item when the cart has all its packs.
    fn amount(&self, item: &Item) -> i64 {
        i64::from(item.packs) * 1000
    }

    fn read(&mut self) -> Result<HeldItems>;

    /// Changes one product from the amount that the cart has to the amount of the item.
    fn change(&mut self, item: &Item, have: i64) -> Result<()>;

    /// The delivery fee of the store for this cart. None means that the store does not show it yet.
    fn fee(&mut self, _items: &[Item]) -> Result<Option<Money>> {
        Ok(None)
    }

    /// What the user still has to do in the cart.
    fn advice(&self) -> &'static str {
        ""
    }

    /// Shows the cart to the user.
    fn show(&mut self) -> Result<()>;
}

/// The products of an order. Two lines of the list can have the same product.
pub fn items(
    order: &Order,
    product: impl Fn(i64, StoreId) -> Option<Product>,
) -> Result<Vec<Item>> {
    let mut items: Vec<Item> = Vec::new();
    for line in &order.lines {
        let product = product(line.line, order.store)
            .ok_or_else(|| Error::data("the plan has a line without a product"))?;
        match items
            .iter_mut()
            .find(|item| item.product.sku == product.sku)
        {
            Some(item) => {
                item.packs += line.packs;
                item.total += line.total;
            }
            None => items.push(Item {
                product,
                packs: line.packs,
                total: line.total,
            }),
        }
    }
    Ok(items)
}

/// Puts the items into the cart and checks the result. Leaves every other product as it is.
/// Returns a message for the user. An error means that the cart is not as the user approved it.
pub fn fill(cart: &mut dyn Cart, items: &[Item]) -> Result<String> {
    let before = cart.read()?;
    let have =
        |cart: &HeldItems, item: &Item| cart.get(&item.product.sku).map_or(0, |held| held.amount);
    for item in items {
        let amount = have(&before, item);
        if amount != cart.amount(item) {
            cart.change(item, amount)
                .map_err(|error| Error::data(format!("{}: {error}", item.product.name)))?;
        }
    }
    let after = cart.read()?;
    let wrong: Vec<&str> = items
        .iter()
        .filter(|item| have(&after, item) != cart.amount(item))
        .map(|item| item.product.name.as_str())
        .collect();
    if !wrong.is_empty() {
        return Err(Error::data(format!(
            "the store did not accept the quantity of {}",
            wrong.join(", ")
        )));
    }
    let other = |cart: &HeldItems| -> BTreeMap<String, i64> {
        let ours = |sku: &String| items.iter().any(|item| item.product.sku == *sku);
        cart.iter()
            .filter(|(sku, _)| !ours(sku))
            .map(|(sku, held)| (sku.clone(), held.amount))
            .collect()
    };
    let others = other(&after);
    if others != other(&before) {
        return Err(Error::data(
            "the other products in the cart changed at the same time. Check every product",
        ));
    }
    let mut message = match items.len() {
        1 => "1 product is in the cart.".to_string(),
        count => format!("{count} products are in the cart."),
    };
    let approved: Money = items.iter().map(|item| item.total).sum();
    let now: Money = items
        .iter()
        .filter_map(|item| after.get(&item.product.sku))
        .map(|held| held.total)
        .sum();
    if now != approved {
        message +=
            &format!(" The price changed: the total is {now} now, and you approved {approved}.");
    }
    if !others.is_empty() {
        message += &format!(
            " The cart also has {} from before.",
            if others.len() == 1 {
                "1 product".into()
            } else {
                format!("{} products", others.len())
            }
        );
    }
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compare::OrderLine;

    /// Sells every product for R$ 5.00. Allows at most `limit` packs.
    struct Store {
        cart: HeldItems,
        limit: i64,
        /// Another product that disappears during the first change.
        race: Option<&'static str>,
    }

    impl Cart for Store {
        fn read(&mut self) -> Result<HeldItems> {
            Ok(self.cart.clone())
        }
        fn change(&mut self, item: &Item, have: i64) -> Result<()> {
            assert_eq!(
                have,
                self.cart
                    .get(&item.product.sku)
                    .map_or(0, |held| held.amount)
            );
            let amount = self.amount(item).min(self.limit * 1000);
            self.cart.insert(
                item.product.sku.clone(),
                Held {
                    amount,
                    total: Money(amount / 2),
                },
            );
            if let Some(sku) = self.race.take() {
                self.cart.remove(sku);
            }
            Ok(())
        }
        fn show(&mut self) -> Result<()> {
            Ok(())
        }
    }

    fn store(cart: &[(&str, i64)]) -> Store {
        let held = |packs: i64| Held {
            amount: packs * 1000,
            total: Money(packs * 500),
        };
        Store {
            cart: cart
                .iter()
                .map(|(sku, packs)| (sku.to_string(), held(*packs)))
                .collect(),
            limit: 99,
            race: None,
        }
    }

    fn item(sku: &str, packs: u32, total: i64) -> Item {
        Item {
            product: Product::new(StoreId::Nicolini, sku, format!("P{sku}"), ""),
            packs,
            total: Money(total),
        }
    }

    #[test]
    fn fills_a_cart_and_keeps_the_other_products() {
        let mut cart = store(&[("1", 5), ("9", 1)]);
        let message = fill(&mut cart, &[item("1", 2, 1000), item("2", 3, 1500)]).unwrap();
        assert_eq!(
            message,
            "2 products are in the cart. The cart also has 1 product from before."
        );
        let amounts: Vec<_> = cart
            .cart
            .iter()
            .map(|(sku, held)| (sku.as_str(), held.amount))
            .collect();
        assert_eq!(amounts, [("1", 2000), ("2", 3000), ("9", 1000)]);
        // A second run changes nothing.
        cart.limit = 0;
        assert!(fill(&mut cart, &[item("1", 2, 1000), item("2", 3, 1500)]).is_ok());
    }

    #[test]
    fn tells_the_user_about_a_new_price() {
        let message = fill(&mut store(&[]), &[item("1", 2, 900)]).unwrap();
        assert_eq!(
            message,
            "1 product is in the cart. The price changed: the total is R$ 10.00 now, and you approved R$ 9.00."
        );
    }

    #[test]
    fn fails_when_the_cart_is_not_as_approved() {
        let mut small = Store {
            limit: 4,
            ..store(&[])
        };
        assert!(
            fill(&mut small, &[item("1", 12, 6000)])
                .unwrap_err()
                .to_string()
                .contains("quantity of P1")
        );
        let mut race = Store {
            race: Some("9"),
            ..store(&[("9", 1)])
        };
        assert!(
            fill(&mut race, &[item("1", 1, 500)])
                .unwrap_err()
                .to_string()
                .contains("other products")
        );
    }

    #[test]
    fn adds_up_lines_with_the_same_product() {
        let line = |line, packs| OrderLine {
            line,
            packs,
            price: Money(500),
            total: Money(500) * packs,
        };
        let order = Order {
            store: StoreId::Nicolini,
            lines: vec![line(1, 2), line(2, 3)],
            items: Money(2500),
            delivery: None,
        };
        let found = items(&order, |_, store| Some(Product::new(store, "7", "P7", ""))).unwrap();
        assert_eq!(found, [item("7", 5, 2500)]);
        assert!(items(&order, |_, _| None).is_err());
    }
}
