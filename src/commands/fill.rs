//! Fills the carts of the approved plan.

use super::Tool;
use groceries::{
    approval::FillState,
    carts,
    error::{Error, Result},
    fill,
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
        let area = db.area()?;
        // One client for each store, so that they do not wait for each other.
        let clients = StoreId::ALL.map(|store| (store, tool.client()));
        let clients = BTreeMap::from(clients);
        fill::run(db, &plan, &|store| {
            carts::open(&clients[&store], &tool.sessions, store, area.clone())
        })?;
    }
    report(tool)
}

fn ended() -> Error {
    Error::input("the approval ended, because the order changed or the user paid")
}

/// Prints what the last run did. It never repeats a change, so only a new approval starts another run.
fn report(tool: &Tool) -> Result<()> {
    let plan = tool.db.approved()?.ok_or_else(ended)?;
    // The user can have changed the list on the page, so the agent does not know this total yet.
    let stores: Vec<&str> = plan.orders.iter().map(|order| order.store.name()).collect();
    println!(
        "The user approved {} for {} with delivery.",
        stores.join(" + "),
        plan.total
    );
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
