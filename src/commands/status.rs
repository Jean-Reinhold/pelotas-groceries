//! Shows what each store still needs.

use super::Tool;
use groceries::{
    carts, delivery,
    error::Result,
    money::Money,
    product::StoreId,
    setup::{ACCOUNTS, Account},
    status::{State, needs_sign_in, next},
    table::table,
};
use std::thread;

pub fn status(tool: &Tool) -> Result<()> {
    let db = &tool.db;
    // Branches of one shop share the account, so each account gets one question.
    let answers = thread::scope(|scope| {
        let jobs: Vec<_> = ACCOUNTS
            .iter()
            .map(|account| {
                scope.spawn(|| {
                    carts::is_signed_in(&tool.client(), &tool.sessions, account.stores[0])
                })
            })
            .collect();
        jobs.into_iter()
            .map(|job| job.join().expect("the job does not panic"))
            .collect::<Vec<_>>()
    });
    let answer = |store: StoreId| {
        let account = Account::of(store)?;
        let at = ACCOUNTS.iter().position(|other| other.key == account.key)?;
        Some(&answers[at])
    };
    let (area, fees, arrivals) = (db.area()?, db.deliveries()?, db.arrivals()?);
    let mut rows = vec![
        [
            "STORE",
            "SIGN-IN",
            "PRODUCTS",
            "AGE",
            "FEE",
            "MINIMUM",
            "ARRIVES BY",
            "NEXT",
        ]
        .map(String::from)
        .to_vec(),
    ];
    for store in StoreId::ALL {
        let answer = answer(store);
        let age = db.catalog_age(store)?;
        let rule = fees.get(&store).copied();
        let state = State {
            // A store that does not answer now can still have a sign-in, so this does not ask for a new one.
            signed_in: !matches!(answer, Some(Ok(false))),
            age,
            area: &area,
            knows_fee: rule.is_some(),
        };
        let signed_in = match answer {
            None => "not needed",
            Some(Ok(true)) => "yes",
            Some(Ok(false)) if needs_sign_in(store) => "no",
            Some(Ok(false)) => "no, optional",
            Some(Err(_)) => "no answer",
        };
        let minimum = rule.unwrap_or_else(|| delivery::published(store)).minimum;
        rows.push(vec![
            store.slug().into(),
            signed_in.into(),
            db.count_products(store)?.to_string(),
            age.map_or("-".into(), |age| match age.as_secs() / 86400 {
                0 => "today".into(),
                1 => "1 day".into(),
                days => format!("{days} days"),
            }),
            rule.map_or("unknown".into(), |rule| rule.fee.to_string()),
            if minimum > Money::ZERO {
                minimum.to_string()
            } else {
                "-".into()
            },
            arrivals
                .get(&store)
                .map_or("unknown".into(), |time| time.replace('T', " ")),
            next(store, &state).unwrap_or_else(|| "ready".into()),
        ]);
    }
    print!("{}", table(&rows));
    for (account, answer) in ACCOUNTS.iter().zip(&answers) {
        if let Err(error) = answer {
            eprintln!("{}: {error}", account.name);
        }
    }
    Ok(())
}
