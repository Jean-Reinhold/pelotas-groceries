//! Starts the fake stores for the browser tests and for a demo, and prints their address. They stop when the standard
//! input closes, with an error after a request that no store knows.
//!
//! Give the address to the tool, together with an empty data folder:
//! GROCERIES_STORES_URL=ADDRESS XDG_DATA_HOME=FOLDER groceries status

#[path = "../tests/stores/mod.rs"]
mod stores;

use std::io;

fn main() -> io::Result<()> {
    let stores = stores::Stores::start();
    println!("{}", stores.address());
    io::copy(&mut io::stdin(), &mut io::sink())?;
    Ok(())
}
