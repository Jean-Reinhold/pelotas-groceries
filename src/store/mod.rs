//! One adapter per store.

pub mod guanabara;
pub mod nicolini;
pub mod peruzzo;
pub mod treichel;

use crate::{error::Result, product::Product};

/// Receives a short message for the user while a long job runs.
pub type Progress<'a> = &'a (dyn Fn(&str) + Sync);

/// A store whose full catalogue the tool can download.
pub trait CatalogSource: Sync {
    fn catalog(&self, progress: Progress) -> Result<Vec<Product>>;
}
