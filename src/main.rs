//! The `groceries` command.

mod commands;

use clap::{Parser, Subcommand};
use commands::{
    Tool,
    account::{address, login, run_setup, show_deliveries},
    catalog::{find, refresh_prices, sync},
    compare::compare,
    fill::fill_carts,
    list::{choose, show_cart, split_quantity},
    page::{close_site, open_site, serve},
    status::status,
};
use groceries::{
    delivery,
    error::{Error, Result},
    money::Money,
    optimize::Delivery,
    product::StoreId,
};
use std::process::ExitCode;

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
    /// Show what each store still needs: the sign-in, the catalogue and the delivery fee
    Status,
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
    /// Buy a line at one store, whatever it costs. With "any", the comparison decides again
    Pick {
        line: i64,
        #[arg(value_name = "STORE | any")]
        store: String,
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
    /// Read the prices of the chosen products, the delivery fees and the first delivery times again.
    /// Without a store, reads every store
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
    Setup,
    /// Sign in to a store. Opens its login page in Chrome only when the saved sign-in does not work
    Login {
        store: StoreId,
        /// Wait this many minutes
        #[arg(long, value_name = "MINUTES", default_value_t = 15)]
        wait: u64,
        /// Read the cookie of the store from the standard input, and open no browser
        #[arg(long, conflicts_with = "wait")]
        cookie: bool,
    },
    /// Fill the carts of the plan that you approved on the page. You check each cart and pay yourself
    Fill {
        /// Wait this many minutes for the approval
        #[arg(long, value_name = "MINUTES", default_value_t = 0)]
        wait: u64,
        /// The user emptied the cart of this store and did not pay, so fill it again
        #[arg(long, value_name = "STORE")]
        again: Vec<StoreId>,
    },
    /// The user paid for the order at a store. Its items leave the list, so that nothing is bought twice
    Paid { store: StoreId },
}

fn parse_money(text: &str) -> std::result::Result<Money, String> {
    Money::parse(text).ok_or_else(|| "use an amount such as 9.90".into())
}

fn run(cli: Cli) -> Result<()> {
    let tool = Tool::open()?;
    let db = &tool.db;
    match cli.command {
        Command::Sync { stores } => sync(&tool, stores),
        Command::Status => status(&tool),
        Command::Find {
            terms,
            limit,
            stores,
            offline,
            json,
        } => find(&tool, &terms, limit, &stores, offline, json),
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
            show_cart(db, false)
        }
        Command::Cart { json } => show_cart(db, json),
        Command::Set { lines } => {
            for line in lines {
                let (id, quantity) = split_quantity(&line)?;
                db.set_quantity(
                    id.parse()
                        .map_err(|_| Error::input(format!("'{line}' is not LINE:QUANTITY")))?,
                    quantity,
                )?;
            }
            show_cart(db, false)
        }
        Command::Remove { lines } => {
            lines
                .into_iter()
                .try_for_each(|line| db.remove_line(line))?;
            show_cart(db, false)
        }
        Command::Clear => db.clear_cart(),
        Command::Choose {
            line,
            choices,
            accept,
        } => choose(db, line, &choices, accept.as_deref()),
        Command::Pick { line, store } => {
            let store = match store.as_str() {
                "any" => None,
                name => Some(name.parse().map_err(Error::Input)?),
            };
            db.pick(line, store)?;
            show_cart(db, false)
        }
        Command::Address { cep, neighbourhood } => address(&tool, cep, neighbourhood),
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
                    by_user: true,
                    ..Delivery::default()
                },
            )?;
            if let Some(arrives) = arrives {
                db.set_arrival(store, &arrives)?;
            }
            show_deliveries(db)
        }
        Command::Club { stores } => db.set_clubs(&stores.into_iter().collect()),
        Command::Compare { all, json } => compare(db, all, json),
        Command::Open => open_site(&tool),
        Command::Close => {
            println!(
                "{}",
                if close_site(&tool)? {
                    "Closed the site."
                } else {
                    "The site is not open."
                }
            );
            Ok(())
        }
        Command::Serve => serve(&tool),
        Command::Setup => run_setup(&tool),
        Command::Refresh { stores } => refresh_prices(&tool, &stores),
        Command::Login {
            store,
            wait,
            cookie,
        } => login(&tool, store, wait, cookie),
        Command::Fill { wait, again } => fill_carts(&tool, wait, &again),
        Command::Paid { store } => {
            db.paid(store)?;
            show_cart(db, false)
        }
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
