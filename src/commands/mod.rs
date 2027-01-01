//! What each command of `groceries` does.

pub mod account;
pub mod catalog;
pub mod compare;
pub mod fill;
pub mod list;
pub mod page;
pub mod status;

use groceries::{
    db::Db,
    error::{Error, Result},
    http::{Client, local_address},
    session::Sessions,
};
use std::{env, fs, os::unix::fs::PermissionsExt, path::PathBuf, time::Duration};

/// With this variable, no command reaches a real store. The tests set it.
const FAKE: &str = "GROCERIES_STORES_URL";

/// What the commands work with.
pub struct Tool {
    /// The folder for the database, the sign-ins and the Chrome profile. The list lives here, so it is not the cache folder.
    pub folder: PathBuf,
    pub db: Db,
    /// The sign-ins of the stores.
    pub sessions: Sessions,
    /// The address of fake stores, for tests.
    fake: Option<String>,
}

impl Tool {
    pub fn open() -> Result<Tool> {
        let folder = env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| env::home_dir().map(|home| home.join(".local/share")))
            .map(|data| data.join("groceries"))
            .ok_or_else(|| Error::input("cannot find your home folder. Set XDG_DATA_HOME"))?;
        let fake = env::var(FAKE).ok().filter(|address| !address.is_empty());
        if let Some(address) = &fake {
            local_address(FAKE, address)?;
        }
        fs::create_dir_all(&folder)?;
        // The folder has the postal code and the sign-in of the user, so nobody else may read it.
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o700))?;
        Ok(Tool {
            db: Db::open(&folder.join("groceries.db"))?,
            sessions: Sessions::new(folder.join("sessions.json")),
            folder,
            fake,
        })
    }

    /// A client for one store. Each client waits between its own requests only, so that stores can work side by side.
    pub fn client(&self) -> Client {
        match &self.fake {
            Some(address) => Client::fake(address),
            None => Client::new(Duration::from_millis(750)),
        }
    }
}
