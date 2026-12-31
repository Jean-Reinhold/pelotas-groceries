//! Downloads the catalogues, searches them, and reads the prices of the chosen products again.

use super::Tool;
use groceries::{
    candidates::{self, Match},
    carts,
    catalog::Catalog,
    compare::active_clubs,
    db::Db,
    error::{Error, Result},
    money::Money,
    product::{Product, StoreId},
    refresh,
    store::{
        CatalogSource, SingleSource, guanabara::Guanabara, nicolini::Nicolini, peruzzo::Peruzzo,
        stok::Stok, treichel::Treichel,
    },
    table::table,
};
use std::{collections::BTreeMap, thread, time::Duration};

/// `sync` without a store downloads only catalogues that are older than this. Carts use prices that the tool reads again.
const FRESH: Duration = Duration::from_secs(7 * 24 * 3600);

fn source(tool: &Tool, store: StoreId) -> Result<Box<dyn CatalogSource>> {
    let http = tool.client();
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
            cookies: tool.sessions.get(carts::STOK)?,
        }),
    })
}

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
        .map(|store| Ok((*store, source(tool, *store)?)))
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
                    let skus: Vec<&str> = known.keys().map(String::as_str).collect();
                    let http = tool.client();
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
    let results: Vec<_> = thread::scope(|scope| {
        let jobs: Vec<_> = stores
            .into_iter()
            .map(|store| {
                let job = scope.spawn(move || {
                    refresh::refresh(db, store, single_source(tool, store)?.as_mut())
                });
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

fn single_source(tool: &Tool, store: StoreId) -> Result<Box<dyn SingleSource>> {
    let http = tool.client();
    Ok(match store {
        StoreId::Treichel => Box::new(Treichel { http }),
        StoreId::Nicolini => Box::new(Nicolini { http }),
        StoreId::Peruzzo => Box::new(Peruzzo { http }),
        StoreId::StokCenter => Box::new(Stok {
            http,
            cookies: tool.sessions.get(carts::STOK)?,
        }),
        branch => Box::new(Guanabara { http, branch }),
    })
}
