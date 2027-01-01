//! One adapter per store.

pub mod nicolini;
pub mod osuper;
pub mod peruzzo;
pub mod stok;
pub mod treichel;

use crate::{
    carts,
    error::Result,
    http::Http,
    product::{Product, StoreId},
    session::Sessions,
};

/// Receives a short message for the user while a long job runs.
pub type Progress<'a> = &'a (dyn Fn(&str) + Sync);

/// A store whose full catalogue the tool can download.
pub trait CatalogSource: Sync {
    fn catalog(&self, progress: Progress) -> Result<Vec<Product>>;
}

/// A store that gives the present price of one known product.
pub trait SingleSource {
    /// None means that the store does not sell the product now.
    fn read(&self, known: &Product) -> Result<Option<Product>>;
}

/// The software behind a shop. Shops on the same platform have the same API.
#[derive(Clone, Copy, Debug)]
pub enum Platform {
    Vtex,
    Osuper(&'static osuper::Shop),
    WooCommerce,
    Mercafacil,
    VipCommerce,
}

impl StoreId {
    pub fn platform(self) -> Platform {
        match self {
            StoreId::Treichel => Platform::Vtex,
            StoreId::GuanabaraDomPedro => Platform::Osuper(&osuper::DOM_PEDRO),
            StoreId::GuanabaraDAlmeida => Platform::Osuper(&osuper::D_ALMEIDA),
            StoreId::GbMix => Platform::Osuper(&osuper::GB_MIX),
            StoreId::Nicolini => Platform::WooCommerce,
            StoreId::Peruzzo => Platform::Mercafacil,
            StoreId::StokCenter => Platform::VipCommerce,
        }
    }

    /// The catalogue of the store has no prices. The tool reads them for the products that it needs.
    pub fn is_live(self) -> bool {
        matches!(self.platform(), Platform::Osuper(_))
    }
}

/// What every adapter can do.
pub trait Adapter: CatalogSource + SingleSource {}
impl<T: CatalogSource + SingleSource> Adapter for T {}

/// The adapter for a store.
pub fn open<'a, H: Http + 'a>(
    store: StoreId,
    http: H,
    sessions: &Sessions,
) -> Result<Box<dyn Adapter + 'a>> {
    Ok(match store.platform() {
        Platform::Vtex => Box::new(treichel::Treichel { http }),
        Platform::Osuper(shop) => Box::new(osuper::Osuper { http, shop }),
        Platform::WooCommerce => Box::new(nicolini::Nicolini { http }),
        Platform::Mercafacil => Box::new(peruzzo::Peruzzo { http }),
        Platform::VipCommerce => Box::new(stok::Stok {
            http,
            cookies: sessions.get(carts::STOK)?,
        }),
    })
}
