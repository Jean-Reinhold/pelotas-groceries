//! The `mercados` command.

use clap::{Parser, Subcommand};
use mercados::{
    catalog::{Catalogs, FRESH},
    error::{Error, Result},
    http::Client,
    product::StoreId,
    store::{
        CatalogSource, guanabara::Guanabara, nicolini::Nicolini, peruzzo::Peruzzo,
        treichel::Treichel,
    },
};
use std::{env, path::PathBuf, process::ExitCode, thread, time::Duration};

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

fn cache_folder() -> Result<PathBuf> {
    env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|home| home.join(".cache")))
        .map(|cache| cache.join("mercados"))
        .ok_or_else(|| Error::input("cannot find your home folder. Set XDG_CACHE_HOME"))
}

fn sync(catalogs: &Catalogs, stores: Vec<StoreId>) -> Result<()> {
    let stores = if stores.is_empty() {
        WITH_CATALOG
            .into_iter()
            .filter(|s| catalogs.age(*s).is_none_or(|age| age > FRESH))
            .collect()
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
                        .and_then(|products| catalogs.save(*store, &products));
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

fn run(cli: Cli) -> Result<()> {
    let catalogs = Catalogs::new(cache_folder()?);
    match cli.command {
        Command::Sync { stores } => sync(&catalogs, stores),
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
