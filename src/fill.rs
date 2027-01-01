//! Fills the carts of an approved plan. It never opens a checkout step.

use crate::{
    approval::FillState,
    cart::Line,
    compare::{Order, Plan},
    db::Db,
    error::{Error, Result},
    money::Money,
    placed::Placed,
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
    /// The lines of the list that it covers, and their quantity.
    pub lines: Vec<(i64, u32)>,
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

    /// Changes one product from the amount that the cart has to another one. Zero takes the product out.
    fn change(&mut self, sku: &str, have: i64, want: i64) -> Result<()>;

    /// The delivery fee of the store for this cart. None means that the store does not show it yet.
    fn fee(&mut self, _items: &[Item]) -> Result<Option<Money>> {
        Ok(None)
    }

    /// What the user still has to do in the cart.
    fn advice(&self) -> String {
        String::new()
    }
}

/// The products of an order. Two lines of the list can have the same product.
pub fn items(order: &Order, list: &[Line]) -> Result<Vec<Item>> {
    let mut items: Vec<Item> = Vec::new();
    for ordered in &order.lines {
        let (line, product) = list
            .iter()
            .find(|line| line.id == ordered.line)
            .and_then(|line| Some((line, line.choices.get(&order.store)?.product.as_ref()?)))
            .ok_or_else(|| Error::data("the plan has a line without a product"))?;
        let covered = (line.id, line.quantity);
        match items
            .iter_mut()
            .find(|item| item.product.sku == product.sku)
        {
            Some(item) => {
                item.packs += ordered.packs;
                item.total += ordered.total;
                item.lines.push(covered);
            }
            None => items.push(Item {
                product: product.clone(),
                packs: ordered.packs,
                total: ordered.total,
                lines: vec![covered],
            }),
        }
    }
    Ok(items)
}

fn amount(cart: &HeldItems, sku: &str) -> i64 {
    cart.get(sku).map_or(0, |held| held.amount)
}

/// Whether everything that the tool put into a cart is gone, although the list still has a line for it. The user paid
/// or emptied the cart, and only the user knows which. After a payment, another fill would buy these lines again.
fn lost_all(db: &Db, placed: &BTreeMap<String, Placed>, cart: &HeldItems) -> Result<bool> {
    let list = db.lines()?;
    let mut lines = placed.values().flat_map(|product| &product.lines);
    Ok(
        lines.any(|(covered, _)| list.iter().any(|line| line.id == *covered))
            && placed.keys().all(|sku| amount(cart, sku) == 0),
    )
}

/// What a fill does with one product.
struct Change<'a> {
    sku: &'a str,
    name: &'a str,
    have: i64,
    want: i64,
    /// What the cart had before the tool used it.
    before: i64,
    /// Empty for a product that leaves the cart.
    lines: &'a [(i64, u32)],
}

impl Change<'_> {
    /// The last plan had this product, and the new one does not.
    fn leaves(&self) -> bool {
        self.lines.is_empty()
    }
}

/// Puts the items into the cart and checks the result. Takes out what an earlier plan put there, and leaves every other
/// product as it is. Returns a message for the user. An error means that the cart is not as the user approved it.
pub fn fill(db: &Db, store: StoreId, cart: &mut dyn Cart, items: &[Item]) -> Result<String> {
    let before = cart.read()?;
    let placed = db.placed(store)?;
    if lost_all(db, &placed, &before)? {
        return Err(Error::Gone);
    }
    let mut changes: Vec<Change> = Vec::new();
    let is_wanted = |sku: &String| items.iter().any(|item| item.product.sku == *sku);
    for (sku, old) in placed.iter().filter(|(sku, _)| !is_wanted(sku)) {
        // When the user changed the amount on the website, it is a product of the user now.
        if amount(&before, sku) == old.amount {
            changes.push(Change {
                sku,
                name: &old.name,
                have: old.amount,
                want: old.before,
                before: old.before,
                lines: &[],
            });
        } else {
            db.forget_placed(store, sku)?;
        }
    }
    let taken = changes.len();
    changes.extend(items.iter().map(|item| {
        let sku = item.product.sku.as_str();
        let have = amount(&before, sku);
        Change {
            sku,
            name: &item.product.name,
            have,
            want: cart.amount(item),
            before: placed
                .get(sku)
                .filter(|old| old.amount == have)
                .map_or(have, |old| old.before),
            lines: &item.lines,
        }
    }));
    let remember = |change: &Change, amount: i64| {
        let placed = Placed {
            name: change.name.to_string(),
            before: change.before,
            amount,
            lines: change.lines.to_vec(),
        };
        db.place(store, change.sku, &placed)
    };
    // The memory follows every single change, so that it is right also after an error in the middle. It never forgets
    // a product that could be in the cart.
    for change in &changes {
        if change.have != change.want
            && let Err(error) = cart.change(change.sku, change.have, change.want)
        {
            // Without an answer, nobody knows whether the store made the change.
            let has_answer = !matches!(error, Error::Network { .. } | Error::Status { .. });
            if !has_answer && !change.leaves() {
                remember(change, change.want)?;
            }
            return Err(Error::data(format!("{}: {error}", change.name)));
        }
        if !change.leaves() {
            remember(change, change.want)?;
        }
    }
    let after = cart.read()?;
    let mut wrong = Vec::new();
    for change in &changes {
        let now = amount(&after, change.sku);
        if now != change.want {
            // At zero, the store refused the product, or the user paid in this second. The next run asks.
            if now > 0 && !change.leaves() {
                remember(change, now)?;
            }
            wrong.push(change.name);
        } else if change.leaves() {
            db.forget_placed(store, change.sku)?;
        }
    }
    if !wrong.is_empty() {
        return Err(Error::data(format!(
            "the store did not accept the quantity of {}",
            wrong.join(", ")
        )));
    }
    let other = |cart: &HeldItems| -> BTreeMap<String, i64> {
        let ours = |sku: &String| changes.iter().any(|change| change.sku == sku);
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
    let count = |count: usize| match count {
        1 => "1 product".to_string(),
        count => format!("{count} products"),
    };
    let mut message = Vec::new();
    match items.len() {
        0 => {}
        1 => message.push("1 product is in the cart.".to_string()),
        many => message.push(format!("{many} products are in the cart.")),
    }
    let approved: Money = items.iter().map(|item| item.total).sum();
    let now: Money = items
        .iter()
        .filter_map(|item| after.get(&item.product.sku))
        .map(|held| held.total)
        .sum();
    if now != approved {
        message.push(format!(
            "The price changed: the total is {now} now, and you approved {approved}."
        ));
    }
    if taken > 0 {
        message.push(format!("{} of your last plan left it.", count(taken)));
    }
    if !others.is_empty() {
        message.push(format!(
            "The cart also has {} from before.",
            count(others.len())
        ));
    }
    Ok(message.join(" "))
}

/// Fills every cart of an approved plan once, and takes the last plan out of the others. OPEN gives the cart of a
/// store. The page and the command read the results from the database.
pub fn run<'a>(
    db: &Db,
    plan: &Plan,
    open: &dyn Fn(StoreId) -> Result<Box<dyn Cart + 'a>>,
) -> Result<()> {
    let save = |store: StoreId, result: Result<String>| match result {
        Ok(message) => db.set_fill(store, FillState::Done, &message),
        Err(error @ Error::Gone) => db.set_fill(store, FillState::Gone, &error.to_string()),
        Err(error) => db.set_fill(store, FillState::Failed, &error.to_string()),
    };
    // Looks at every used cart before the first change. Otherwise a new cart could get a product that the user paid
    // at another store.
    let used = db.stores_with_placed()?;
    let mut is_gone = false;
    for &store in &used {
        let cart = open(store).and_then(|mut cart| cart.read());
        // A store that does not answer fails below.
        if let Ok(cart) = cart
            && lost_all(db, &db.placed(store)?, &cart)?
        {
            save(store, Err(Error::Gone))?;
            is_gone = true;
        }
    }
    if is_gone {
        return Ok(());
    }
    for store in used {
        if plan.orders.iter().any(|order| order.store == store) {
            continue;
        }
        let result = open(store).and_then(|mut cart| fill(db, store, cart.as_mut(), &[]));
        let is_out = result.is_ok();
        save(store, result.map_err(|error| match error {
            Error::Gone => error,
            error => Error::data(format!(
                "{error}. This cart still has your last plan, so the new one has to wait. Take its products out on the website, or try again"
            )),
        }))?;
        // The same item in two carts could be paid twice.
        if !is_out {
            return Ok(());
        }
    }
    // One store that fails does not stop the others.
    let list = db.lines()?;
    for order in &plan.orders {
        db.set_fill(order.store, FillState::Filling, "")?;
        let result = open(order.store).and_then(|mut cart| {
            let items = items(order, &list)?;
            let mut message = fill(db, order.store, cart.as_mut(), &items)?;
            match (cart.fee(&items), order.delivery) {
                (Ok(Some(now)), Some(planned)) if now != planned => {
                    message += &format!(" Delivery costs {now} for this cart, not {planned}.");
                }
                (Ok(Some(_)), _) => {}
                _ => message += " Check the delivery fee before you pay.",
            }
            Ok(message + &cart.advice())
        });
        save(order.store, result)?;
    }
    Ok(())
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
        fn change(&mut self, sku: &str, have: i64, want: i64) -> Result<()> {
            assert_eq!(have, self.cart.get(sku).map_or(0, |held| held.amount));
            let amount = want.min(self.limit * 1000);
            if amount == 0 {
                self.cart.remove(sku);
                return Ok(());
            }
            self.cart.insert(
                sku.to_string(),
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

    /// An item for the line with the number of its SKU.
    fn item(sku: &str, packs: u32, total: i64) -> Item {
        Item {
            product: Product::new(NICOLINI, sku, format!("P{sku}"), ""),
            packs,
            total: Money(total),
            lines: vec![(sku.parse().unwrap(), packs)],
        }
    }

    const NICOLINI: StoreId = StoreId::Nicolini;

    fn amounts(store: &Store) -> Vec<(&str, i64)> {
        let held = store.cart.iter();
        held.map(|(sku, held)| (sku.as_str(), held.amount))
            .collect()
    }

    #[test]
    fn fills_a_cart_and_keeps_the_other_products() {
        let (db, mut cart) = (Db::in_memory().unwrap(), store(&[("1", 5), ("9", 1)]));
        let order = [item("1", 2, 1000), item("2", 3, 1500)];
        let message = fill(&db, NICOLINI, &mut cart, &order).unwrap();
        assert_eq!(
            message,
            "2 products are in the cart. The cart also has 1 product from before."
        );
        assert_eq!(amounts(&cart), [("1", 2000), ("2", 3000), ("9", 1000)]);
        // A second run changes nothing.
        cart.limit = 0;
        assert!(fill(&db, NICOLINI, &mut cart, &order).is_ok());
    }

    #[test]
    fn a_new_plan_takes_the_old_one_out() {
        // The user had 5 packs of the first product and one of the last.
        let (db, mut cart) = (Db::in_memory().unwrap(), store(&[("1", 5), ("9", 1)]));
        let old = [item("1", 7, 3500), item("2", 3, 1500), item("3", 1, 500)];
        fill(&db, NICOLINI, &mut cart, &old).unwrap();
        // The user changes one product on the website, so it belongs to the user now.
        cart.change("3", 1000, 4000).unwrap();
        let message = fill(&db, NICOLINI, &mut cart, &[item("4", 1, 500)]).unwrap();
        assert_eq!(
            message,
            "1 product is in the cart. 2 products of your last plan left it. The cart also has 2 products from before."
        );
        let now = [("1", 5000), ("3", 4000), ("4", 1000), ("9", 1000)];
        assert_eq!(amounts(&cart), now);
        // Another store got the whole order.
        let message = fill(&db, NICOLINI, &mut cart, &[]).unwrap();
        assert!(message.starts_with("1 product of your last plan left it."));
        assert_eq!(amounts(&cart), [("1", 5000), ("3", 4000), ("9", 1000)]);
        assert!(db.stores_with_placed().unwrap().is_empty());
    }

    #[test]
    fn asks_about_a_cart_only_when_a_line_could_be_bought_twice() {
        let (db, mut cart) = (Db::in_memory().unwrap(), store(&[]));
        let line = db.add_line("leite", 1).unwrap();
        let order = [item(&line.to_string(), 1, 500)];
        for _ in 0..2 {
            fill(&db, NICOLINI, &mut cart, &order).unwrap();
        }
        cart.cart.clear();
        for order in [&order[..], &[]] {
            let result = fill(&db, NICOLINI, &mut cart, order);
            assert!(matches!(result, Err(Error::Gone)));
        }
        assert_eq!(amounts(&cart), []);
        // The list of last week is over, so nothing can be bought twice.
        db.clear_cart().unwrap();
        fill(&db, NICOLINI, &mut cart, &order).unwrap();
    }

    #[test]
    fn remembers_a_product_when_the_answer_of_the_store_is_lost() {
        struct Silent(Store, bool);
        impl Cart for Silent {
            fn read(&mut self) -> Result<HeldItems> {
                self.0.read()
            }
            fn change(&mut self, sku: &str, have: i64, want: i64) -> Result<()> {
                if self.1 {
                    return Err(Error::data("sold out"));
                }
                self.0.change(sku, have, want)?;
                Err(Error::Network {
                    host: "store.example".into(),
                    reason: "timeout".into(),
                })
            }
        }
        let db = Db::in_memory().unwrap();
        let mut cart = Silent(store(&[]), true);
        // A clear refusal leaves nothing in the cart.
        assert!(fill(&db, NICOLINI, &mut cart, &[item("1", 1, 500)]).is_err());
        assert!(db.placed(NICOLINI).unwrap().is_empty());
        cart.1 = false;
        assert!(fill(&db, NICOLINI, &mut cart, &[item("1", 1, 500)]).is_err());
        assert_eq!(db.placed(NICOLINI).unwrap()["1"].amount, 1000);
        // Another plan takes it out, although no answer ever comes. The second try sees that it is gone.
        assert!(fill(&db, NICOLINI, &mut cart, &[]).is_err());
        assert_eq!(amounts(&cart.0), []);
        fill(&db, NICOLINI, &mut cart, &[]).unwrap();
        assert!(db.placed(NICOLINI).unwrap().is_empty());
    }

    #[test]
    fn looks_at_every_used_cart_before_the_first_change() {
        use std::{cell::RefCell, rc::Rc};
        /// The cart of one store that every run opens again.
        struct Shared(Rc<RefCell<Store>>);
        impl Cart for Shared {
            fn read(&mut self) -> Result<HeldItems> {
                self.0.borrow_mut().read()
            }
            fn change(&mut self, sku: &str, have: i64, want: i64) -> Result<()> {
                self.0.borrow_mut().change(sku, have, want)
            }
        }
        const PERUZZO: StoreId = StoreId::Peruzzo;
        let db = Db::in_memory().unwrap();
        let lines = ["1", "2"].map(|sku| {
            let line = db.add_line("leite", 1).unwrap();
            for store in [NICOLINI, PERUZZO] {
                let product = Product {
                    price: Some(Money(500)),
                    ..Product::new(store, sku, "LEITE", "")
                };
                db.choose(line, store, Some(&product), 1, None).unwrap();
                db.set_delivery(store, &Default::default()).unwrap();
            }
            db.pick(line, Some(NICOLINI)).unwrap();
            line
        });
        let carts = [NICOLINI, PERUZZO].map(|id| (id, Rc::new(RefCell::new(store(&[])))));
        let carts = BTreeMap::from(carts);
        let run = |stores: &[StoreId]| {
            db.approve(stores, 1000).unwrap();
            let plan = db.approved().unwrap().unwrap();
            let open = |id| -> Result<Box<dyn Cart>> { Ok(Box::new(Shared(carts[&id].clone()))) };
            run(&db, &plan, &open).unwrap();
            let fills = db.fills().unwrap();
            stores
                .iter()
                .map(|id| fills.get(id).map(|fill| fill.state))
                .collect::<Vec<_>>()
        };
        assert_eq!(run(&[NICOLINI]), [Some(FillState::Done)]);
        // The user pays for both, says nothing, and buys the second one at another store.
        carts[&NICOLINI].borrow_mut().cart.clear();
        db.pick(lines[1], Some(PERUZZO)).unwrap();
        assert_eq!(run(&[NICOLINI, PERUZZO]), [Some(FillState::Gone), None]);
        assert!(carts.values().all(|cart| cart.borrow().cart.is_empty()));
    }

    #[test]
    fn tells_the_user_about_a_new_price() {
        let db = Db::in_memory().unwrap();
        let message = fill(&db, NICOLINI, &mut store(&[]), &[item("1", 2, 900)]).unwrap();
        assert_eq!(
            message,
            "1 product is in the cart. The price changed: the total is R$ 10.00 now, and you approved R$ 9.00."
        );
    }

    #[test]
    fn fails_when_the_cart_is_not_as_approved() {
        let db = Db::in_memory().unwrap();
        let mut small = Store {
            limit: 4,
            ..store(&[])
        };
        let error = fill(&db, NICOLINI, &mut small, &[item("1", 12, 6000)]).unwrap_err();
        assert!(error.to_string().contains("quantity of P1"));
        // The memory has what the store accepted, so the next plan can take it out.
        assert_eq!(db.placed(NICOLINI).unwrap()["1"].amount, 4000);
        fill(&db, NICOLINI, &mut small, &[]).unwrap();
        assert_eq!(amounts(&small), []);

        let mut race = Store {
            race: Some("9"),
            ..store(&[("9", 1)])
        };
        let error = fill(&db, NICOLINI, &mut race, &[item("1", 1, 500)]).unwrap_err();
        assert!(error.to_string().contains("other products"));
    }

    #[test]
    fn adds_up_lines_with_the_same_product() {
        let db = Db::in_memory().unwrap();
        let ordered = [2, 3].map(|packs| {
            let line = db.add_line("leite", packs).unwrap();
            let product = Product::new(NICOLINI, "7", "P7", "");
            db.choose(line, NICOLINI, Some(&product), packs, None)
                .unwrap();
            OrderLine {
                line,
                packs,
                price: Money(500),
                total: Money(500) * packs,
            }
        });
        let order = Order {
            store: NICOLINI,
            lines: ordered.to_vec(),
            items: Money(2500),
            delivery: None,
        };
        let found = items(&order, &db.lines().unwrap()).unwrap();
        assert_eq!(
            (found.len(), found[0].packs, found[0].total),
            (1, 5, Money(2500))
        );
        assert_eq!(found[0].lines, [(ordered[0].line, 2), (ordered[1].line, 3)]);
        assert!(items(&order, &[]).is_err());
    }
}
