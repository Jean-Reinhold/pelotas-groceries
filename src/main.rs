//! The `mercados` command.

use clap::{Parser, Subcommand};
use mercados::{
    db::Db,
    error::{Error, Result},
    http::Client,
    product::StoreId,
    store::{
        CatalogSource, guanabara::Guanabara, nicolini::Nicolini, peruzzo::Peruzzo,
        treichel::Treichel,
    },
    table::table,
};
use std::{env, path::PathBuf, process::ExitCode, thread, time::Duration};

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
}

/// The stores whose catalogue the tool can download.
const WITH_CATALOG: [StoreId; 5] = [
    StoreId::Treichel,
    StoreId::GuanabaraDomPedro,
    StoreId::GuanabaraDAlmeida,
    StoreId::Nicolini,
    StoreId::Peruzzo,
];

fn source(store: StoreId) -> Result<Box<dyn CatalogSource>> {
    let http = Client::new(Duration::from_millis(750));
    Ok(match store {
        StoreId::Treichel => Box::new(Treichel { http }),
        StoreId::GuanabaraDomPedro | StoreId::GuanabaraDAlmeida => Box::new(Guanabara {
            http,
            branch: store,
        }),
        StoreId::Nicolini => Box::new(Nicolini { http }),
        StoreId::Peruzzo => Box::new(Peruzzo { http }),
        StoreId::Amazon => {
            return Err(Error::input(
                "Amazon is too large for a catalogue. The tool looks up its products live",
            ));
        }
    })
}

/// The folder for the database and the Chrome profile. Carts live here, so it is not the cache folder.
fn data_folder() -> Result<PathBuf> {
    env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|home| home.join(".local/share")))
        .map(|data| data.join("mercados"))
        .ok_or_else(|| Error::input("cannot find your home folder. Set XDG_DATA_HOME"))
}

fn sync(db: &Db, stores: Vec<StoreId>) -> Result<()> {
    let stores = if stores.is_empty() {
        let mut old = Vec::new();
        for store in WITH_CATALOG {
            if db.catalog_age(store)?.is_none_or(|age| age > FRESH) {
                old.push(store);
            }
        }
        old
    } else {
        stores
    };
    let sources = stores
        .iter()
        .map(|store| Ok((*store, source(*store)?)))
        .collect::<Result<Vec<_>>>()?;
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
            "live, in Chrome"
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

fn run(cli: Cli) -> Result<()> {
    let db = Db::open(&data_folder()?.join("mercados.db"))?;
    match cli.command {
        Command::Sync { stores } => sync(&db, stores),
        Command::Stores => stores(&db),
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("mercados: {error}");
            ExitCode::FAILURE
        }
    }
}
