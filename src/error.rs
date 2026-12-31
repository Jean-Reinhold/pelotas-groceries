//! What can go wrong between this tool and a store.

use std::io;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The store denies access or limits the rate. The caller must stop and must not retry.
    #[error("{host} refused the request with HTTP {status}. Stopped")]
    Refused { host: String, status: u16 },
    #[error("{host} answered with HTTP {status}")]
    Status { host: String, status: u16 },
    #[error("no answer from {host}: {reason}")]
    Network { host: String, reason: String },
    /// The store sent something that the adapter does not understand.
    #[error("{0}")]
    Data(String),
    /// A cart lost everything that the tool put there. Only the user knows whether that is a paid order.
    #[error("The products of the last fill are no longer in this cart. Did you pay for them?")]
    Gone,
    /// The user asked for something that cannot work.
    #[error("{0}")]
    Input(String),
    #[error("{0}")]
    File(#[from] io::Error),
}

impl Error {
    pub fn data(message: impl Into<String>) -> Error {
        Error::Data(message.into())
    }

    pub fn input(message: impl Into<String>) -> Error {
        Error::Input(message.into())
    }
}
