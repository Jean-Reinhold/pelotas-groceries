//! Prints the comparison.

use groceries::{
    compare::{Comparison, Gap, Plan},
    db::{Db, now},
    error::{Error, Result},
    money::Money,
    table::table,
};

pub fn compare(db: &Db, all: bool, json: bool) -> Result<()> {
    let result = Comparison::load(db)?;
    if json {
        println!(
            "{}",
            serde_json::to_string(&result).map_err(|e| Error::data(e.to_string()))?
        );
        return Ok(());
    }
    let alone = |plan: &&Plan| plan.orders.len() == 1;
    let limit = if all { usize::MAX } else { 8 };
    let shown = result
        .plans
        .iter()
        .take(limit)
        .chain(result.plans.iter().skip(limit).filter(alone));
    let names = |plan: &Plan| {
        plan.orders
            .iter()
            .map(|o| o.store.name())
            .collect::<Vec<_>>()
            .join(" + ")
    };
    let assumed = |plan: &Plan| {
        plan.orders
            .iter()
            .any(|o| result.deliveries.get(&o.store).is_some_and(|d| d.assumed))
    };
    let missing = |plan: &Plan| {
        let ids: Vec<String> = plan.missing.iter().map(i64::to_string).collect();
        if ids.is_empty() {
            "-".into()
        } else {
            format!("line {}", ids.join(", "))
        }
    };
    let items = |plan: &Plan| {
        plan.orders
            .iter()
            .map(|o| o.items)
            .sum::<Money>()
            .to_string()
    };
    let mut rows = vec![
        [
            "STORES",
            "ITEMS",
            "DELIVERY",
            "TOTAL",
            "ARRIVES BY",
            "MISSING",
        ]
        .map(String::from)
        .to_vec(),
    ];
    for plan in shown {
        let delivery: Money = plan.orders.iter().filter_map(|o| o.delivery).sum();
        rows.push(vec![
            names(plan),
            items(plan),
            format!(
                "{delivery}{}",
                if assumed(plan) { " (assumed)" } else { "" }
            ),
            plan.total.to_string(),
            result
                .arrives(plan)
                .map_or("unknown".into(), |time| time.replace('T', " ")),
            missing(plan),
        ]);
    }
    println!("{}", table(&rows));
    let open: Vec<&Plan> = result.incomplete.iter().filter(alone).collect();
    if !open.is_empty() {
        println!(
            "# Unknown delivery fee, so not part of the comparison. Set it with: groceries delivery STORE FEE"
        );
        let mut rows = vec![
            ["STORE", "ITEMS WITHOUT DELIVERY", "MISSING"]
                .map(String::from)
                .to_vec(),
        ];
        rows.extend(
            open.into_iter()
                .map(|plan| vec![names(plan), items(plan), missing(plan)]),
        );
        println!("{}", table(&rows));
    }
    let old = result.old_prices(now());
    if old > 0 {
        println!("# {old} prices are older than a day or have no date. Run: groceries refresh\n");
    }
    let Some(best) = result.plans.first() else {
        println!(
            "No plan has a known price. The orders are below the minimum, a delivery fee is unknown, or no line has a product yet."
        );
        return Ok(());
    };
    println!(
        "# Best plan: {}{}",
        best.total,
        if best.proven {
            ""
        } else {
            " (the cart is too large to prove that no cheaper one exists)"
        }
    );
    for order in &best.orders {
        let fee = order.delivery.map_or("unknown delivery fee".into(), |fee| {
            format!("delivery {fee}")
        });
        println!("\n{}: {}, {fee}", order.store, order.items);
        let mut rows = Vec::new();
        for item in &order.lines {
            let product = result
                .lines
                .iter()
                .find(|l| l.id == item.line)
                .map(|l| &l.choices[&order.store]);
            let name = product
                .and_then(|c| c.product.as_ref())
                .map_or("", |p| &p.name);
            let note = product
                .and_then(|c| c.note.as_ref())
                .map_or(String::new(), |n| format!(" (differs: {n})"));
            rows.push(vec![
                format!("  {} x", item.packs),
                item.price.to_string(),
                item.total.to_string(),
                format!("{name}{note}"),
            ]);
        }
        print!("{}", table(&rows));
    }
    let gaps = |gaps: &[Gap]| {
        gaps.iter()
            .map(|g| format!("line {} at {}", g.line, g.store))
            .collect::<Vec<_>>()
            .join(", ")
    };
    if !result.undecided.is_empty() {
        println!("\nNo decision yet: {}", gaps(&result.undecided));
    }
    if !result.unavailable.is_empty() {
        println!(
            "\nNot enough stock or no price: {}",
            gaps(&result.unavailable)
        );
    }
    Ok(())
}
