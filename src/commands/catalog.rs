//! Downloads the catalogues, searches them, and reads the prices of the chosen products again.

use super::{Tool, account::read_fee};
use groceries::{
    candidates::{self, Match},
    catalog::Catalog,
    compare::active_clubs,
    db::Db,
    error::{Error, Result},
    money::Money,
    optimize::Delivery,
    product::{Product, StoreId},
    refresh,
    store::{self, Platform, osuper::Osuper},
    table::table,
};
use std::{collections::BTreeMap, thread, time::Duration};

/// `sync` without a store downloads only catalogues that are older than this. Carts use prices that the tool reads again.
const FRESH: Duration = Duration::from_secs(7 * 24 * 3600);

pub fn sync(tool: &Tool, stores: Vec<StoreId>) -> Result<()> {
    let db = &tool.db;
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
        .map(|store| Ok((*store, store::open(*store, tool.client(), &tool.sessions)?)))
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

pub fn stores(db: &Db) -> Result<()> {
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
fn read_live(tool: &Tool, terms: &[String], limit: usize, stores: &[StoreId]) -> Result<()> {
    let db = &tool.db;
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
                    let Platform::Osuper(shop) = branch.platform() else {
                        return Ok(());
                    };
                    let skus: Vec<&str> = known.keys().map(String::as_str).collect();
                    let http = tool.client();
                    let on_sale = Osuper { http, shop }.prices(&skus)?;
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

pub fn find(
    tool: &Tool,
    terms: &[String],
    limit: usize,
    stores: &[StoreId],
    offline: bool,
    json: bool,
) -> Result<()> {
    let db = &tool.db;
    let wanted = |store: &StoreId| stores.is_empty() || stores.contains(store);
    let live: Vec<StoreId> = StoreId::ALL
        .into_iter()
        .filter(|s| s.is_live() && wanted(s) && !offline)
        .collect();
    read_live(tool, terms, limit, &live)?;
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

pub fn refresh_prices(tool: &Tool, wanted: &[StoreId]) -> Result<()> {
    let db = &tool.db;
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
    let known = db.deliveries()?;
    let by_user = |store| known.get(&store).is_some_and(|fee: &Delivery| fee.by_user);
    let results: Vec<_> = thread::scope(|scope| {
        let jobs: Vec<_> = stores
            .into_iter()
            .map(|store| {
                let job = scope.spawn(move || {
                    let source = store::open(store, tool.client(), &tool.sessions);
                    let changes = source.and_then(|source| refresh::refresh(db, store, &*source));
                    // The user knows better what the store charges.
                    let fee = (!by_user(store)).then(|| read_fee(tool, store));
                    (changes, fee)
                });
                (store, job)
            })
            .collect();
        jobs.into_iter()
            .map(|(store, job)| (store, job.join().expect("the job does not panic")))
            .collect()
    });
    let mut failed = 0;
    for (store, (changes, fee)) in results {
        match changes {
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
        match fee {
            Some(Ok((now, _))) => {
                let before = known.get(&store).map(|before| before.fee);
                if before != Some(now.fee) {
                    let before = before.map_or("unknown".into(), |fee| fee.to_string());
                    println!("{store}: delivery: {before} -> {}", now.fee);
                }
            }
            // The comparison still works with the old fee, or with an assumed one.
            Some(Err(error)) => eprintln!("{store}: did not read the delivery fee: {error}"),
            None => {}
        }
    }
    if failed > 0 {
        Err(Error::data("some prices are from before"))
    } else {
        Ok(())
    }
}
