//! One adapter per store.

pub mod guanabara;
pub mod nicolini;
pub mod peruzzo;
pub mod stok;
pub mod treichel;

use crate::{error::Result, product::Product};

/// Receives a short message for the user while a long job runs.
pub type Progress<'a> = &'a (dyn Fn(&str) + Sync);

/// A store whose full catalogue the tool can download.
pub trait CatalogSource: Sync {
    fn catalog(&self, progress: Progress) -> Result<Vec<Product>>;
}

/// A store that gives prices only for one search at a time.
pub trait LiveSource {
    fn search(&mut self, query: &str) -> Result<Vec<Product>>;
}

/// A store that gives the present price of one known product.
pub trait SingleSource {
    /// None means that the store does not sell the product now.
    fn read(&mut self, known: &Product) -> Result<Option<Product>>;
}

/// Encodes text for one part of a web address.
pub(crate) fn url_part(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}
