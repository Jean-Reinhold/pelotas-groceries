//! Fills the carts of the approved plan.

use super::Tool;
use groceries::{
    approval::FillState,
    carts,
    compare::{Order, Plan},
    error::{Error, Result},
    fill::{self, Cart, Item},
    http::Client,
    product::StoreId,
};
use std::{
    collections::BTreeMap,
    fs::File,
    thread,
    time::{Duration, Instant},
};

/// Fills the carts once for each approval, and prints the result. Waits for the approval, and for a run of the page.
pub fn fill_carts(tool: &Tool, wait: u64, again: &[StoreId]) -> Result<()> {
    let db = &tool.db;
    for store in again {
        db.forget_cart(*store)?;
    }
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
    // The page starts a run too, so this one waits for it.
    let lock = File::create(tool.folder.join("fill.lock"))?;
    lock.lock()?;
    if db.waits_for_fill()? {
        let plan = db.approved()?.ok_or_else(ended)?;
        run(tool, &plan)?;
    }
    report(tool)
}

fn ended() -> Error {
    Error::input("the approval ended, because the order changed or the user paid")
}

/// Prints what the last run did. It never repeats a change, so only a new approval starts another run.
fn report(tool: &Tool) -> Result<()> {
    let plan = tool.db.approved()?.ok_or_else(ended)?;
    let mut failed = 0;
    for (store, fill) in tool.db.fills()? {
        if fill.state == FillState::Done {
            println!("{store}: {}", fill.message);
            continue;
        }
        failed += 1;
        eprintln!("{store}: {}", fill.message);
        if fill.state == FillState::Gone {
            let slug = store.slug();
            eprintln!(
                "  Ask the user. If the order is paid, run: groceries paid {slug}. If not, run: groceries fill --again {slug}"
            );
        }
    }
    if failed > 0 {
        return Err(Error::data(format!(
            "{} of {} carts are not ready",
            failed.min(plan.orders.len()),
            plan.orders.len()
        )));
    }
    println!(
        "Every cart is ready. The page has a link to each one. Nothing is ordered until the user pays."
    );
    Ok(())
}

fn run(tool: &Tool, plan: &Plan) -> Result<()> {
    let (db, area) = (&tool.db, tool.db.area()?);
    let old = db.stores_with_placed()?;
    let ordered = plan.orders.iter().map(|order| order.store);
    let clients: BTreeMap<StoreId, Client> = (old.iter().copied().chain(ordered))
        .map(|store| (store, tool.client()))
        .collect();
    let open = |store: StoreId| carts::open(&clients[&store], &tool.sessions, store, area.clone());

    // Asks before the first change. Otherwise the new carts could have products that the user paid at another store.
    let mut gone = false;
    for &store in &old {
        // A store that does not answer fails below.
        if open(store)
            .is_ok_and(|mut cart| fill::is_gone(db, store, cart.as_mut()).unwrap_or_default())
        {
            gone = true;
            let question =
                "The products of the last fill are no longer in this cart. Did you pay for them?";
            db.set_fill(store, FillState::Gone, question)?;
        }
    }
    if gone {
        return Ok(());
    }
    // One store that fails does not stop the others.
    let save = |store: StoreId, result: Result<String>| match result {
        Ok(message) => db.set_fill(store, FillState::Done, &message),
        Err(error) => db.set_fill(store, FillState::Failed, &error.to_string()),
    };
    for &store in &old {
        if plan.orders.iter().all(|order| order.store != store) {
            let result = open(store).and_then(|mut cart| fill::fill(db, store, cart.as_mut(), &[]));
            save(
                store,
                result.map_err(|error| {
                    Error::data(format!(
                        "{error}. The cart still has products of your last plan. Take them out on the website"
                    ))
                }),
            )?;
        }
    }
    let list = db.lines()?;
    for order in &plan.orders {
        db.set_fill(order.store, FillState::Filling, "")?;
        let result = open(order.store).and_then(|mut cart| {
            let items = fill::items(order, &list)?;
            fill_cart(tool, order, &items, cart.as_mut())
        });
        save(order.store, result)?;
    }
    Ok(())
}

fn fill_cart(tool: &Tool, order: &Order, items: &[Item], cart: &mut dyn Cart) -> Result<String> {
    let mut message = fill::fill(&tool.db, order.store, cart, items)?;
    match (cart.fee(items), order.delivery) {
        (Ok(Some(now)), Some(planned)) if now != planned => {
            message += &format!(" Delivery costs {now} for this cart, not {planned}.");
        }
        (Ok(Some(_)), _) => {}
        _ => message += " Check the delivery fee before you pay.",
    }
    message += &cart.advice();
    Ok(message)
}
