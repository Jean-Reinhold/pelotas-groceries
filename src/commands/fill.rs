//! Fills the carts of the approved plan.

use super::Tool;
use groceries::{
    approval::FillState,
    carts::{GuanabaraCart, NicoliniCart, PeruzzoCart, StokCart, TreichelCart},
    compare::Order,
    error::{Error, Result},
    fill::{self, Cart, Item},
    product::StoreId,
};
use std::{
    fs::File,
    thread,
    time::{Duration, Instant},
};

pub fn fill_carts(tool: &Tool, wait: u64) -> Result<()> {
    let db = &tool.db;
    let deadline = Instant::now() + Duration::from_secs(wait * 60);
    while db.approved()?.is_none() {
        if Instant::now() >= deadline {
            return Err(Error::input(
                "the user approved no plan. Run groceries open, and ask the user to click the button on the page",
            ));
        }
        thread::sleep(Duration::from_secs(1));
    }
    // Two runs at once could change each other's products without a message. spec/Cart.tla shows how.
    // The page starts a run too, so this one waits for it. A second run finds the products and changes nothing.
    let lock = File::create(tool.folder.join("fill.lock"))?;
    lock.lock()?;
    let plan = db
        .approved()?
        .ok_or_else(|| Error::input("the approval ended, because the order changed"))?;
    let lines = db.lines()?;
    let product = |id: i64, store: StoreId| {
        lines
            .iter()
            .find(|line| line.id == id)?
            .choices
            .get(&store)?
            .product
            .clone()
    };
    let mut failed = 0;
    // One store that fails does not stop the others.
    for order in &plan.orders {
        db.set_fill(order.store, FillState::Filling, "")?;
        let result = fill::items(order, product).and_then(|items| fill_cart(tool, order, &items));
        match result {
            Ok(message) => {
                println!("{}: {message}", order.store);
                db.set_fill(order.store, FillState::Done, &message)?;
            }
            Err(error) => {
                failed += 1;
                eprintln!("{}: {error}", order.store);
                db.set_fill(order.store, FillState::Failed, &error.to_string())?;
            }
        }
    }
    if failed > 0 {
        return Err(Error::data(format!(
            "{failed} of {} carts are not ready",
            plan.orders.len()
        )));
    }
    println!(
        "Every cart is ready. The page has a link to each one. Nothing is ordered until the user pays."
    );
    Ok(())
}

fn fill_cart(tool: &Tool, order: &Order, items: &[Item]) -> Result<String> {
    let (db, http, sessions) = (&tool.db, &tool.client(), &tool.sessions);
    let mut cart: Box<dyn Cart + '_> = match order.store {
        StoreId::Treichel => Box::new(TreichelCart::open(http, sessions, db.cep()?)?),
        StoreId::Nicolini => Box::new(NicoliniCart::open(http, sessions, db.neighbourhood()?)?),
        StoreId::Peruzzo => Box::new(PeruzzoCart::open(http, sessions)?),
        StoreId::StokCenter => Box::new(StokCart::open(http, sessions)?),
        branch => Box::new(GuanabaraCart::open(http, sessions, branch)?),
    };
    let mut message = fill::fill(cart.as_mut(), items)?;
    match (cart.fee(items), order.delivery) {
        (Ok(Some(now)), Some(planned)) if now != planned => {
            message += &format!(" Delivery costs {now} for this cart, not {planned}.");
        }
        (Ok(Some(_)), _) => {}
        _ => message += " Check the delivery fee before you pay.",
    }
    message += cart.advice();
    Ok(message)
}
