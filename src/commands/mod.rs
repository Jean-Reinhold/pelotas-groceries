//! What each command of `groceries` does.

pub mod account;
pub mod catalog;
pub mod compare;
pub mod fill;
pub mod list;
pub mod page;

use groceries::{
    error::{Error, Result},
    http::Client,
    session::Sessions,
};
use std::{env, path::PathBuf, time::Duration};

pub fn client() -> Client {
    Client::new(Duration::from_millis(750))
}

/// The folder for the database and the Chrome profile. Carts live here, so it is not the cache folder.
pub fn data_folder() -> Result<PathBuf> {
    env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|home| home.join(".local/share")))
        .map(|data| data.join("groceries"))
        .ok_or_else(|| Error::input("cannot find your home folder. Set XDG_DATA_HOME"))
}

/// The sign-ins of the stores.
pub fn sessions() -> Result<Sessions> {
    Ok(Sessions::new(data_folder()?.join("sessions.json")))
}
