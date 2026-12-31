//! Where the user lives, the sign-ins, and what the stores charge for the delivery.

use super::{Tool, catalog::sync};
use groceries::{
    browser::Browser,
    carts::{self, GuanabaraCart, PeruzzoCart, StokCart},
    db::Db,
    delivery,
    error::{Error, Result},
    money::Money,
    product::{Product, StoreId},
    setup,
    table::table,
};
use std::{
    env,
    io::{self, IsTerminal},
    time::Duration,
};

/// Opens a tab for a sign-in, in the Chrome window of this tool or in the Chrome at GROCERIES_CHROME_URL.
fn open_browser(tool: &Tool) -> Result<Browser> {
    match other_chrome() {
        Some(address) => Browser::attach(&address),
        None => Browser::open(&tool.folder.join("chrome")),
    }
}

/// A Chrome that is not the one of this tool, for example the user's own.
fn other_chrome() -> Option<String> {
    env::var("GROCERIES_CHROME_URL")
        .ok()
        .filter(|address| !address.is_empty())
}

/// A product that the store can sell now, to ask for the delivery fee.
fn sample(db: &Db, store: StoreId) -> Result<Product> {
    let products = db.catalog(store)?;
    let best = products
        .into_iter()
        .max_by_key(|p| p.max_quantity.unwrap_or(u32::MAX));
    best.ok_or_else(|| {
        Error::input(format!(
            "no catalogue for {store}. Run: groceries sync {}",
            store.slug()
        ))
    })
}

pub fn address(tool: &Tool, cep: Option<String>, neighbourhood: Option<String>) -> Result<()> {
    let db = &tool.db;
    if let Some(cep) = cep {
        db.set_cep(&cep)?;
    }
    if let Some(name) = neighbourhood {
        db.set_neighbourhood(&name)?;
    }
    let http = tool.client();
    let mut fees = Vec::new();
    if let Some(cep) = db.cep()? {
        let answer = sample(db, StoreId::Treichel)
            .and_then(|p| delivery::treichel(&http, &cep, &[(&p.sku, 1)]));
        fees.push((StoreId::Treichel, answer));
    }
    if let Some(name) = db.neighbourhood()? {
        let answer =
            sample(db, StoreId::Nicolini).and_then(|p| delivery::nicolini(&http, &name, &p.sku));
        fees.push((StoreId::Nicolini, answer.map(|fee| (fee, None))));
    }
    for (store, answer) in fees {
        match answer {
            Ok((fee, arrives)) => {
                db.set_delivery(store, &fee)?;
                if let Some(arrives) = arrives {
                    db.set_arrival(store, &arrives)?;
                }
            }
            Err(error) => eprintln!("{store}: {error}"),
        }
    }
    show_deliveries(db)
}

pub fn show_deliveries(db: &Db) -> Result<()> {
    let known = db.deliveries()?;
    let arrivals = db.arrivals()?;
    let mut rows = vec![
        ["STORE", "FEE", "MINIMUM", "FREE FROM", "ARRIVES BY"]
            .map(String::from)
            .to_vec(),
    ];
    for store in StoreId::ALL {
        let rule = known
            .get(&store)
            .copied()
            .unwrap_or_else(|| delivery::published(store));
        let fee = if known.contains_key(&store) {
            rule.fee.to_string()
        } else {
            "unknown".into()
        };
        let minimum = if rule.minimum > Money::ZERO {
            rule.minimum.to_string()
        } else {
            "-".into()
        };
        rows.push(vec![
            store.slug().into(),
            fee,
            minimum,
            rule.free_from.map_or("-".into(), |m| m.to_string()),
            arrivals
                .get(&store)
                .map_or("unknown".into(), |time| time.replace("T", " ")),
        ]);
    }
    print!("{}", table(&rows));
    Ok(())
}

pub fn run_setup(tool: &Tool, check: bool) -> Result<()> {
    let (db, http, sessions) = (&tool.db, tool.client(), &tool.sessions);
    let is_signed_in =
        |account: &setup::Account| carts::is_signed_in(&http, sessions, account.stores[0]);
    if check {
        for account in &setup::ACCOUNTS {
            let state = if is_signed_in(account)? {
                "signed in"
            } else {
                "not signed in"
            };
            println!("{}: {state}", account.name);
        }
        return Ok(());
    }
    if !io::stdin().is_terminal() {
        return Err(Error::input(
            "setup asks questions. Run it in your own terminal: groceries setup",
        ));
    }
    let (mut input, mut output) = (io::stdin().lock(), io::stdout());
    println!(
        "Your answers and your sign-in stay on this computer, in {}.\n",
        tool.folder.display()
    );
    let known = |value: Option<String>| value.map_or(String::new(), |value| format!(" [{value}]"));
    if let Some(cep) = setup::ask(
        &format!("Postal code (CEP){}:", known(db.cep()?)),
        &mut input,
        &mut output,
    )? {
        db.set_cep(&cep)?;
    }
    let question = format!("Neighbourhood{}:", known(db.neighbourhood()?));
    if let Some(name) = setup::ask(&question, &mut input, &mut output)? {
        db.set_neighbourhood(&name)?;
    }
    println!();
    let mut browser = None;
    for account in &setup::ACCOUNTS {
        let signed_in = setup::sign_in(account.name, &mut input, &mut output, || {
            if is_signed_in(account)? {
                return Ok(true);
            }
            let browser = match &mut browser {
                Some(browser) => browser,
                None => browser.insert(open_browser(tool)?),
            };
            account.is_signed_in(browser)?;
            // The cookies of a visitor are useful too: Stok Center shows its prices with them.
            account.save(browser, sessions)?;
            is_signed_in(account)
        })?;
        if signed_in {
            // The rest of the setup works without this fee.
            if let Err(error) = read_account(tool, account.stores) {
                eprintln!("{}: {error}", account.name);
            }
        }
    }
    drop(browser);
    println!();
    sync(tool, Vec::new())?;
    address(tool, None, None)
}

pub fn login(tool: &Tool, store: StoreId, wait: u64) -> Result<()> {
    let account = setup::ACCOUNTS
        .iter()
        .find(|account| account.stores.contains(&store));
    let Some(account) = account else {
        println!("{store} needs no account.");
        return Ok(());
    };
    let (http, sessions) = (tool.client(), &tool.sessions);
    // Another Chrome can have a newer sign-in, so the user who names one always gets it.
    if other_chrome().is_some() || !carts::is_signed_in(&http, sessions, store)? {
        let mut browser = open_browser(tool)?;
        if !account.is_signed_in(&mut browser)? {
            println!(
                "Sign in to {} or create an account in the Chrome window. This command goes on by itself.",
                account.name
            );
            if !account.wait_for_sign_in(&mut browser, Duration::from_secs(wait * 60))? {
                return Err(Error::input(format!(
                    "nobody signed in to {} in {wait} minutes",
                    account.name
                )));
            }
        }
        account.save(&mut browser, sessions)?;
        drop(browser);
        if !carts::is_signed_in(&http, sessions, store)? {
            return Err(Error::data(format!(
                "{} does not take the sign-in outside Chrome",
                account.name
            )));
        }
    }
    println!(
        "{}: signed in. The next commands need no browser.",
        account.name
    );
    read_account(tool, account.stores)
}

/// Saves what only the account of the user shows: the fee for its address, and the club prices.
fn read_account(tool: &Tool, stores: &[StoreId]) -> Result<()> {
    let (db, http, sessions) = (&tool.db, tool.client(), &tool.sessions);
    for &store in stores {
        let (delivery, arrives) = match store {
            StoreId::Peruzzo => (PeruzzoCart::open(&http, sessions)?.delivery(None)?, None),
            StoreId::StokCenter => StokCart::open(&http, sessions)?.delivery(1)?,
            // Their fees depend on the area in the settings, and not on an account.
            StoreId::Treichel | StoreId::Nicolini => continue,
            branch => GuanabaraCart::open(&http, sessions, branch)?.delivery()?,
        };
        db.set_delivery(store, &delivery)?;
        // An old time is worse than none, so this also clears it.
        db.set_arrival(store, arrives.as_deref().unwrap_or_default())?;
        if !store.club_is_open() {
            // Peruzzo and Stok Center give the club price to every customer who is signed in.
            let mut clubs = db.clubs()?;
            clubs.insert(store);
            db.set_clubs(&clubs)?;
        }
        let from = match delivery.minimum {
            Money::ZERO => String::new(),
            minimum => format!(", for orders from {minimum}"),
        };
        println!(
            "{store}: delivery to the address of your account costs {}{from}.",
            delivery.fee
        );
    }
    Ok(())
}
