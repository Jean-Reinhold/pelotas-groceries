//! The `groceries` command.

use clap::{Parser, Subcommand};
use groceries::{
    approval::FillState,
    browser::Browser,
    candidates::{self, Match},
    carts::{self, GuanabaraCart, NicoliniCart, PeruzzoCart, StokCart, TreichelCart},
    catalog::Catalog,
    compare::{Comparison, Gap, Order, Plan, active_clubs},
    db::{Db, now},
    delivery,
    error::{Error, Result},
    fill::{self, Cart, Item},
    http::Client,
    money::Money,
    optimize::Delivery,
    product::{Product, StoreId},
    refresh,
    session::Sessions,
    setup,
    site::{Actions, Site},
    specs,
    store::{
        CatalogSource, SingleSource, guanabara::Guanabara, nicolini::Nicolini, peruzzo::Peruzzo,
        stok::Stok, treichel::Treichel,
    },
    table::table,
};
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File},
    io::{self, IsTerminal, Read, Write},
    net::TcpStream,
    os::unix::{
        fs::{OpenOptionsExt, PermissionsExt},
        process::CommandExt,
    },
    path::PathBuf,
    process::{self, ExitCode, Stdio},
    thread,
    time::{Duration, Instant},
};

/// `sync` without a store downloads only catalogues that are older than this. Carts use prices that the tool reads again.
const FRESH: Duration = Duration::from_secs(7 * 24 * 3600);

/// Compares grocery carts across the online supermarkets of Pelotas, Brazil.
/// This tool cannot place an order. Check out on the website of the store.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Download the catalogue of the stores. Without a store, downloads each one that is older than 7 days
    Sync { stores: Vec<StoreId> },
    /// Show how many products each catalogue has, and its age
    Stores,
    /// List products that could fit, for each TERM and store. Quote a term that has several words
    Find {
        #[arg(required = true)]
        terms: Vec<String>,
        /// Products per store
        #[arg(long, default_value_t = 8)]
        limit: usize,
        /// Search only these stores
        #[arg(long = "store")]
        stores: Vec<StoreId>,
        /// Do not ask the stores. Guanabara then has names but often no prices
        #[arg(long)]
        offline: bool,
        #[arg(long)]
        json: bool,
    },
    /// Add lines to the cart, for example "leite integral 1l:6=Whole milk, 1 L".
    /// The search needs the Portuguese name. The page shows the label
    Add {
        #[arg(required = true, value_name = "NAME[:QUANTITY][=LABEL]")]
        lines: Vec<String>,
    },
    /// Show the cart and what is still open
    Cart {
        #[arg(long)]
        json: bool,
    },
    /// Change the quantity of a line
    Set {
        #[arg(required = true, value_name = "LINE:QUANTITY")]
        lines: Vec<String>,
    },
    /// Remove lines from the cart
    Remove {
        #[arg(required = true, value_name = "LINE")]
        lines: Vec<i64>,
    },
    /// Remove every line
    Clear,
    /// Record the product for a line at each store, or "none" when nothing fits.
    /// Without xPACKS, the number of packs is the quantity of the line
    Choose {
        line: i64,
        #[arg(required = true, value_name = "STORE:SKU[xPACKS] | STORE:none")]
        choices: Vec<String>,
        /// Accept products that differ from the line, and say why. The comparison shows the reason
        #[arg(long, value_name = "REASON")]
        accept: Option<String>,
    },
    /// Set the delivery address area and read the fees of the stores
    Address {
        /// The postal code, for example 96010-300
        #[arg(long)]
        cep: Option<String>,
        /// The neighbourhood, for example Centro. Nicolini needs it
        #[arg(long)]
        neighbourhood: Option<String>,
    },
    /// Set the delivery rule of a store by hand, as its checkout shows it
    Delivery {
        store: StoreId,
        /// The fee in BRL, for example 9.90
        #[arg(value_parser = parse_money)]
        fee: Money,
        /// The smallest order that the store delivers
        #[arg(long, value_parser = parse_money)]
        minimum: Option<Money>,
        /// Orders from this amount have free delivery
        #[arg(long, value_parser = parse_money)]
        free_from: Option<Money>,
        /// The latest arrival, for example 2026-12-31T12:00
        #[arg(long)]
        arrives: Option<String>,
    },
    /// Set the stores whose club you are a member of. Without a store, clears the list
    Club { stores: Vec<StoreId> },
    /// Read the prices of the chosen products again. Without a store, reads every store
    Refresh { stores: Vec<StoreId> },
    /// Price the cart at each store and at every combination, with delivery
    Compare {
        /// Show every combination, not only the best 8
        #[arg(long)]
        all: bool,
        #[arg(long)]
        json: bool,
    },
    /// Open the comparison page in your browser. It shows every later change of the cart
    Open,
    /// Close the comparison page
    Close,
    #[command(hide = true)]
    Serve,
    /// Set your delivery area and sign in to the stores. Run it in your own terminal
    Setup {
        /// Only show which stores you are signed in to
        #[arg(long)]
        check: bool,
    },
    /// Sign in to a store. Opens its login page in Chrome only when the saved sign-in does not work
    Login {
        store: StoreId,
        /// Wait this many minutes
        #[arg(long, value_name = "MINUTES", default_value_t = 15)]
        wait: u64,
    },
    /// Fill the carts of the plan that you approved on the page. You check each cart and pay yourself
    Fill {
        /// Wait this many minutes for the approval
        #[arg(long, value_name = "MINUTES", default_value_t = 0)]
        wait: u64,
    },
}

fn client() -> Client {
    Client::new(Duration::from_millis(750))
}

fn source(store: StoreId) -> Result<Box<dyn CatalogSource>> {
    let http = client();
    Ok(match store {
        StoreId::Treichel => Box::new(Treichel { http }),
        StoreId::GuanabaraDomPedro | StoreId::GuanabaraDAlmeida => Box::new(Guanabara {
            http,
            branch: store,
        }),
        StoreId::Nicolini => Box::new(Nicolini { http }),
        StoreId::Peruzzo => Box::new(Peruzzo { http }),
        StoreId::StokCenter => Box::new(Stok {
            http,
            cookies: sessions()?.get(carts::STOK)?,
        }),
    })
}

/// The folder for the database and the Chrome profile. Carts live here, so it is not the cache folder.
fn data_folder() -> Result<PathBuf> {
    env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|home| home.join(".local/share")))
        .map(|data| data.join("groceries"))
        .ok_or_else(|| Error::input("cannot find your home folder. Set XDG_DATA_HOME"))
}

/// The sign-ins of the stores.
fn sessions() -> Result<Sessions> {
    Ok(Sessions::new(data_folder()?.join("sessions.json")))
}

/// Opens a tab for a sign-in, in the Chrome window of this tool or in the Chrome at GROCERIES_CHROME_URL.
fn open_browser() -> Result<Browser> {
    match other_chrome() {
        Some(address) => Browser::attach(&address),
        None => Browser::open(&data_folder()?.join("chrome")),
    }
}

/// A Chrome that is not the one of this tool, for example the user's own.
fn other_chrome() -> Option<String> {
    env::var("GROCERIES_CHROME_URL")
        .ok()
        .filter(|address| !address.is_empty())
}

fn sync(db: &Db, stores: Vec<StoreId>) -> Result<()> {
    let stores = if stores.is_empty() {
        let mut old = Vec::new();
        for store in StoreId::ALL {
            if db.catalog_age(store)?.is_none_or(|age| age > FRESH) {
                old.push(store);
            }
        }
        old
    } else {
        stores
    };
    let sources: Vec<_> = stores
        .iter()
        .map(|store| Ok((*store, source(*store)?)))
        .collect::<Result<_>>()?;
    let failed = thread::scope(|scope| {
        let jobs: Vec<_> = sources
            .iter()
            .map(|(store, source)| {
                scope.spawn(move || {
                    eprintln!("{store}: downloading the catalogue");
                    let count = source
                        .catalog(&|message| eprintln!("{store}: {message}"))
                        .and_then(|products| db.save_catalog(*store, &products));
                    match &count {
                        Ok(count) => eprintln!("{store}: saved {count} products"),
                        Err(error) => {
                            eprintln!("{store}: {error}. The old catalogue did not change")
                        }
                    }
                    count.is_err()
                })
            })
            .collect();
        jobs.into_iter()
            .map(|job| job.join().unwrap_or(true))
            .filter(|failed| *failed)
            .count()
    });
    if failed > 0 {
        return Err(Error::data(format!(
            "{failed} of {} stores failed",
            stores.len()
        )));
    }
    Ok(())
}

fn stores(db: &Db) -> Result<()> {
    let mut rows = vec![
        ["STORE", "PRODUCTS", "AGE", "PRICES"]
            .map(String::from)
            .to_vec(),
    ];
    for store in StoreId::ALL {
        let age = db
            .catalog_age(store)?
            .map_or("-".into(), |age| format!("{} days", age.as_secs() / 86400));
        let prices = if store.is_live() {
            "live, for each search"
        } else {
            "in the catalogue"
        };
        rows.push(vec![
            store.slug().into(),
            db.catalog(store)?.len().to_string(),
            age,
            prices.into(),
        ]);
    }
    print!("{}", table(&rows));
    Ok(())
}

/// Reads the prices of the products that could fit, at the stores whose catalogue has none. A store that fails is
/// left out, and the others go on.
fn read_live(db: &Db, terms: &[String], limit: usize, stores: &[StoreId]) -> Result<()> {
    let mut catalogs = BTreeMap::new();
    for &store in stores {
        catalogs.insert(store, Catalog::new(db.catalog(store)?));
    }
    let mut wanted: BTreeMap<StoreId, BTreeMap<String, Product>> = BTreeMap::new();
    for term in terms {
        // Many names of the catalogue are not on sale today, so this asks for more than the list shows.
        for (store, found) in candidates::find(db, &catalogs, term, limit.saturating_mul(2))? {
            let products = found
                .into_iter()
                .map(|c| (c.product.sku.clone(), c.product));
            wanted.entry(store).or_default().extend(products);
        }
    }
    thread::scope(|scope| {
        let jobs: Vec<_> = wanted
            .iter()
            .map(|(&branch, known)| {
                let job = scope.spawn(move || {
                    let skus: Vec<&str> = known.keys().map(String::as_str).collect();
                    let http = client();
                    let on_sale = Guanabara { http, branch }.prices(&skus)?;
                    let mut now: BTreeMap<&str, Product> = known
                        .iter()
                        .map(|(sku, product)| (sku.as_str(), refresh::not_sold(product)))
                        .collect();
                    for product in on_sale {
                        if let Some(entry) = now.get_mut(product.sku.as_str()) {
                            *entry = product;
                        }
                    }
                    db.save_live(&mut now.into_values().collect::<Vec<_>>())
                });
                (branch, job)
            })
            .collect();
        for (store, job) in jobs {
            if let Err(error) = job.join().expect("the job does not panic") {
                eprintln!("{store}: {error}. The list has no live prices of this store");
            }
        }
    });
    Ok(())
}

fn find(
    db: &Db,
    terms: &[String],
    limit: usize,
    stores: &[StoreId],
    offline: bool,
    json: bool,
) -> Result<()> {
    let wanted = |store: &StoreId| stores.is_empty() || stores.contains(store);
    let live: Vec<StoreId> = StoreId::ALL
        .into_iter()
        .filter(|s| s.is_live() && wanted(s) && !offline)
        .collect();
    read_live(db, terms, limit, &live)?;
    let mut catalogs = BTreeMap::new();
    for store in StoreId::ALL.into_iter().filter(wanted) {
        catalogs.insert(store, Catalog::new(db.catalog(store)?));
    }
    let clubs = active_clubs(db)?;
    let mut all = Vec::new();
    for term in terms {
        let found = candidates::find(db, &catalogs, term, limit)?;
        if json {
            all.push(serde_json::json!({"term": term, "stores": found}));
            continue;
        }
        println!("# {term}");
        let mut rows = vec![
            [
                "STORE:SKU",
                "PRICE",
                "CLUB",
                "SIZE",
                "COMPARE",
                "MATCH",
                "NAME",
            ]
            .map(String::from)
            .to_vec(),
        ];
        let money = |price: Option<Money>| price.map_or("-".into(), |p| p.to_string());
        for candidate in found.values().flatten() {
            let p = &candidate.product;
            let compare = p
                .content
                .zip(p.unit_price(clubs.contains(&p.store)))
                .map_or("-".into(), |(c, price)| {
                    format!("{price}/{}", c.unit.symbol())
                });
            let kind = match candidate.kind {
                Match::AllWords => "all",
                Match::Barcode => "barcode",
                Match::SomeWords => "some",
            };
            rows.push(vec![
                format!("{}:{}", p.store.slug(), p.sku),
                money(p.price.map(|price| p.cost(price, 1))),
                money(p.club_price.map(|price| p.cost(price, 1))),
                p.content.map_or("-".into(), |c| c.to_string()),
                compare,
                kind.into(),
                p.name.clone(),
            ]);
        }
        println!("{}", table(&rows));
    }
    if json {
        println!("{}", serde_json::Value::from(all));
    }
    Ok(())
}

fn refresh_prices(db: &Db, wanted: &[StoreId]) -> Result<()> {
    let mut stores = Vec::new();
    for store in StoreId::ALL {
        if (wanted.is_empty() || wanted.contains(&store)) && !refresh::chosen(db, store)?.is_empty()
        {
            stores.push(store);
        }
    }
    if stores.is_empty() {
        return Err(Error::input(
            "no line of the cart has a product at these stores yet",
        ));
    }
    let results: Vec<_> = thread::scope(|scope| {
        let jobs: Vec<_> = stores
            .into_iter()
            .map(|store| {
                let job = scope
                    .spawn(move || refresh::refresh(db, store, single_source(store)?.as_mut()));
                (store, job)
            })
            .collect();
        jobs.into_iter()
            .map(|(store, job)| (store, job.join().expect("the job does not panic")))
            .collect()
    });
    let mut failed = 0;
    for (store, result) in results {
        match result {
            Ok(changes) if changes.is_empty() => println!("{store}: no price changed"),
            Ok(changes) => {
                for change in changes {
                    let text = |price: Option<Money>| {
                        price.map_or("not sold now".into(), |p| p.to_string())
                    };
                    println!(
                        "{store}: {}: {} -> {}",
                        change.name,
                        text(change.before),
                        text(change.now)
                    );
                }
            }
            Err(error) => {
                failed += 1;
                eprintln!("{store}: {error}. Its other prices are from before");
            }
        }
    }
    if failed > 0 {
        Err(Error::data("some prices are from before"))
    } else {
        Ok(())
    }
}

fn single_source(store: StoreId) -> Result<Box<dyn SingleSource>> {
    let http = client();
    Ok(match store {
        StoreId::Treichel => Box::new(Treichel { http }),
        StoreId::Nicolini => Box::new(Nicolini { http }),
        StoreId::Peruzzo => Box::new(Peruzzo { http }),
        StoreId::StokCenter => Box::new(Stok {
            http,
            cookies: sessions()?.get(carts::STOK)?,
        }),
        branch => Box::new(Guanabara { http, branch }),
    })
}

/// Splits "leite 1l:6". A text without a number after the last colon is a name with quantity 1.
fn split_quantity(text: &str) -> Result<(&str, u32)> {
    match text.rsplit_once(':') {
        Some((name, quantity))
            if quantity.bytes().all(|b| b.is_ascii_digit()) && !quantity.is_empty() =>
        {
            Ok((
                name,
                quantity
                    .parse()
                    .map_err(|_| Error::input(format!("the quantity in '{text}' is too large")))?,
            ))
        }
        _ => Ok((text, 1)),
    }
}

fn show_cart(db: &Db, json: bool) -> Result<()> {
    let lines = db.lines()?;
    if json {
        println!(
            "{}",
            serde_json::to_string(&lines).map_err(|e| Error::data(e.to_string()))?
        );
        return Ok(());
    }
    if lines.is_empty() {
        println!("The cart is empty.");
        return Ok(());
    }
    let mut rows = vec![
        ["LINE", "QTY", "NAME", "STORE", "PACKS", "PRICE", "PRODUCT"]
            .map(String::from)
            .to_vec(),
    ];
    for line in &lines {
        rows.push(vec![
            line.id.to_string(),
            line.quantity.to_string(),
            line.name.clone(),
        ]);
        for (store, choice) in &line.choices {
            let price = choice
                .product
                .as_ref()
                .and_then(|p| p.price.map(|price| p.cost(price, 1)))
                .map_or("-".into(), |p| p.to_string());
            let name = choice
                .product
                .as_ref()
                .map_or("nothing suitable", |p| &p.name);
            rows.push(vec![
                "".into(),
                "".into(),
                "".into(),
                store.slug().into(),
                choice.packs.to_string(),
                price,
                name.into(),
            ]);
        }
    }
    print!("{}", table(&rows));
    Ok(())
}

fn choose(db: &Db, id: i64, choices: &[String], accept: Option<&str>) -> Result<()> {
    let line = db.lines()?.into_iter().find(|line| line.id == id);
    let line = line.ok_or_else(|| Error::input(format!("the cart has no line {id}")))?;
    let mut parsed = Vec::new();
    for text in choices {
        let wrong = || {
            Error::input(format!(
                "'{text}' is not STORE:SKU, STORE:SKUxPACKS or STORE:none"
            ))
        };
        let (store, sku) = text.split_once(':').ok_or_else(wrong)?;
        let store: StoreId = store.parse().map_err(Error::Input)?;
        if sku == "none" {
            parsed.push((store, None, 1));
            continue;
        }
        let (sku, packs) = match sku.rsplit_once('x') {
            Some((sku, packs)) => (sku, packs.parse().map_err(|_| wrong())?),
            None => (sku, line.quantity),
        };
        let product = db.product(store, sku)?.ok_or_else(|| {
            Error::input(format!(
                "{store} has no product {sku} in the database. Run: groceries find"
            ))
        })?;
        if product.price.is_none() {
            return Err(Error::input(format!(
                "no price for {store} {sku} yet. Run groceries find without --offline"
            )));
        }
        parsed.push((store, Some(product), packs));
    }
    let mut refused = Vec::new();
    for (store, product, packs) in &parsed {
        if let Some(product) = product {
            let found = specs::differences(&line.name, line.quantity, product, *packs);
            refused.extend(
                found
                    .into_iter()
                    .map(|text| (*store, format!("{store}, {}: {text}", product.name))),
            );
        }
    }
    let texts: Vec<&str> = refused.iter().map(|(_, text)| text.as_str()).collect();
    if !refused.is_empty() && accept.is_none_or(|reason| reason.trim().is_empty()) {
        return Err(Error::input(format!(
            "nothing changed, because products differ from the line:\n  {}\nChoose another product or number of packs, or use none. If the user accepts the difference, add --accept REASON",
            texts.join("\n  ")
        )));
    }
    // Every choice is valid, so the command changes all of them or none.
    for (store, product, packs) in parsed {
        let note = accept.filter(|_| refused.iter().any(|(differs, _)| *differs == store));
        db.choose(id, store, product.as_ref(), packs, note)?;
    }
    show_cart(db, false)
}

fn parse_money(text: &str) -> std::result::Result<Money, String> {
    Money::parse(text).ok_or_else(|| "use an amount such as 9.90".into())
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

fn address(db: &Db, cep: Option<String>, neighbourhood: Option<String>) -> Result<()> {
    if let Some(cep) = cep {
        db.set_cep(&cep)?;
    }
    if let Some(name) = neighbourhood {
        db.set_neighbourhood(&name)?;
    }
    let http = client();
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

fn show_deliveries(db: &Db) -> Result<()> {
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

fn compare(db: &Db, all: bool, json: bool) -> Result<()> {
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
        ["STORES", "ITEMS", "DELIVERY", "TOTAL", "MISSING"]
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

/// The file with the port and the secret of the running site.
fn site_file() -> Result<PathBuf> {
    Ok(data_folder()?.join("site"))
}

fn serve(db: &Db) -> Result<()> {
    let mut random = [0u8; 16];
    File::open("/dev/urandom")?.read_exact(&mut random)?;
    let secret: String = random.iter().map(|b| format!("{b:02x}")).collect();
    let site = Site::new(secret.clone())?;
    let path = site_file()?;
    let _ = fs::remove_file(&path);
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)?;
    writeln!(file, "{} {secret}", site.port())?;
    drop(file);
    let sessions = sessions()?;
    let result = site.run(
        db,
        &Actions {
            approved: &start_fill,
            link: &|store| carts::link(&sessions, store),
        },
    );
    let _ = fs::remove_file(&path);
    result
}

/// Fills the carts of the approved plan in the background. The page shows how far it is.
fn start_fill() -> Result<()> {
    let mut job = process::Command::new(env::current_exe()?)
        .arg("fill")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    thread::spawn(move || job.wait());
    Ok(())
}

/// The port and the secret of a site that answers.
fn running_site() -> Result<Option<(u16, String)>> {
    let Ok(text) = fs::read_to_string(site_file()?) else {
        return Ok(None);
    };
    let Some((port, secret)) = text.trim().split_once(' ') else {
        return Ok(None);
    };
    let Ok(port) = port.parse() else {
        return Ok(None);
    };
    Ok(TcpStream::connect(("127.0.0.1", port))
        .is_ok()
        .then(|| (port, secret.to_string())))
}

fn open_site() -> Result<()> {
    if running_site()?.is_none() {
        process::Command::new(env::current_exe()?)
            .arg("serve")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            // The site goes on when the terminal of the agent closes.
            .process_group(0)
            .spawn()?;
    }
    for _ in 0..50 {
        if let Some((port, _)) = running_site()? {
            let url = format!("http://127.0.0.1:{port}/");
            println!("{url}");
            let opened = ["open", "xdg-open"].iter().any(|opener| {
                process::Command::new(opener)
                    .arg(&url)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success())
            });
            if !opened {
                eprintln!("groceries: could not open a browser. Open the address above");
            }
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(Error::data("the site did not start"))
}

fn close_site() -> Result<bool> {
    let Some((port, secret)) = running_site()? else {
        return Ok(false);
    };
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    write!(
        stream,
        "POST /close HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{secret}",
        secret.len()
    )?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    Ok(answer.starts_with("HTTP/1.1 200"))
}

fn run_setup(db: &Db, check: bool) -> Result<()> {
    let (http, sessions) = (client(), sessions()?);
    let is_signed_in =
        |account: &setup::Account| carts::is_signed_in(&http, &sessions, account.stores[0]);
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
        data_folder()?.display()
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
                None => browser.insert(open_browser()?),
            };
            account.is_signed_in(browser)?;
            // The cookies of a visitor are useful too: Stok Center shows its prices with them.
            account.save(browser, &sessions)?;
            is_signed_in(account)
        })?;
        if signed_in {
            // The rest of the setup works without this fee.
            if let Err(error) = read_account(db, account.stores) {
                eprintln!("{}: {error}", account.name);
            }
        }
    }
    drop(browser);
    println!();
    sync(db, Vec::new())?;
    address(db, None, None)
}

fn login(db: &Db, store: StoreId, wait: u64) -> Result<()> {
    let account = setup::ACCOUNTS
        .iter()
        .find(|account| account.stores.contains(&store));
    let Some(account) = account else {
        println!("{store} needs no account.");
        return Ok(());
    };
    let (http, sessions) = (client(), sessions()?);
    // Another Chrome can have a newer sign-in, so the user who names one always gets it.
    if other_chrome().is_some() || !carts::is_signed_in(&http, &sessions, store)? {
        let mut browser = open_browser()?;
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
        account.save(&mut browser, &sessions)?;
        drop(browser);
        if !carts::is_signed_in(&http, &sessions, store)? {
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
    read_account(db, account.stores)
}

/// Saves what only the account of the user shows: the fee for its address, and the club prices.
fn read_account(db: &Db, stores: &[StoreId]) -> Result<()> {
    let (http, sessions) = (client(), sessions()?);
    for &store in stores {
        let (delivery, arrives) = match store {
            StoreId::Peruzzo => (PeruzzoCart::open(&http, &sessions)?.delivery(None)?, None),
            StoreId::StokCenter => StokCart::open(&http, &sessions)?.delivery(1)?,
            // Their fees depend on the area in the settings, and not on an account.
            StoreId::Treichel | StoreId::Nicolini => continue,
            branch => GuanabaraCart::open(&http, &sessions, branch)?.delivery()?,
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

fn fill_carts(db: &Db, wait: u64) -> Result<()> {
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
    let lock = File::create(data_folder()?.join("fill.lock"))?;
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
        let result = fill::items(order, product).and_then(|items| fill_cart(db, order, &items));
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

fn fill_cart(db: &Db, order: &Order, items: &[Item]) -> Result<String> {
    let (http, sessions) = (&client(), &sessions()?);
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

fn run(cli: Cli) -> Result<()> {
    let folder = data_folder()?;
    fs::create_dir_all(&folder)?;
    // The folder has the postal code and the sign-in of the user, so nobody else may read it.
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700))?;
    let db = Db::open(&folder.join("groceries.db"))?;
    match cli.command {
        Command::Sync { stores } => sync(&db, stores),
        Command::Stores => stores(&db),
        Command::Find {
            terms,
            limit,
            stores,
            offline,
            json,
        } => find(&db, &terms, limit, &stores, offline, json),
        Command::Add { lines } => {
            for line in lines {
                let (line, label) = line
                    .split_once('=')
                    .map_or((line.as_str(), None), |(line, label)| (line, Some(label)));
                let (name, quantity) = split_quantity(line)?;
                let id = db.add_line(name, quantity)?;
                if let Some(label) = label {
                    db.set_label(id, label)?;
                }
            }
            show_cart(&db, false)
        }
        Command::Cart { json } => show_cart(&db, json),
        Command::Set { lines } => {
            for line in lines {
                let (id, quantity) = split_quantity(&line)?;
                db.set_quantity(
                    id.parse()
                        .map_err(|_| Error::input(format!("'{line}' is not LINE:QUANTITY")))?,
                    quantity,
                )?;
            }
            show_cart(&db, false)
        }
        Command::Remove { lines } => {
            lines
                .into_iter()
                .try_for_each(|line| db.remove_line(line))?;
            show_cart(&db, false)
        }
        Command::Clear => db.clear_cart(),
        Command::Choose {
            line,
            choices,
            accept,
        } => choose(&db, line, &choices, accept.as_deref()),
        Command::Address { cep, neighbourhood } => address(&db, cep, neighbourhood),
        Command::Delivery {
            store,
            fee,
            minimum,
            free_from,
            arrives,
        } => {
            let minimum = minimum.unwrap_or(delivery::published(store).minimum);
            db.set_delivery(
                store,
                &Delivery {
                    fee,
                    minimum,
                    free_from,
                    assumed: false,
                },
            )?;
            if let Some(arrives) = arrives {
                db.set_arrival(store, &arrives)?;
            }
            show_deliveries(&db)
        }
        Command::Club { stores } => db.set_clubs(&stores.into_iter().collect()),
        Command::Compare { all, json } => compare(&db, all, json),
        Command::Open => open_site(),
        Command::Close => {
            println!(
                "{}",
                if close_site()? {
                    "Closed the site."
                } else {
                    "The site is not open."
                }
            );
            Ok(())
        }
        Command::Serve => serve(&db),
        Command::Setup { check } => run_setup(&db, check),
        Command::Refresh { stores } => refresh_prices(&db, &stores),
        Command::Login { store, wait } => login(&db, store, wait),
        Command::Fill { wait } => fill_carts(&db, wait),
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("groceries: {error}");
            ExitCode::FAILURE
        }
    }
}
