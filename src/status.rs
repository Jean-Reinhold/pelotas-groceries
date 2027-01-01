//! What a store still needs before the tool can compare it and fill its cart.

use crate::{carts::Area, product::StoreId, setup::Account, store::Platform};
use std::time::Duration;

/// Prices change every day, but the products of a store do not. Carts use prices that the tool reads again.
pub const FRESH: Duration = Duration::from_secs(7 * 24 * 3600);

/// What the tool knows about a store.
pub struct State<'a> {
    pub signed_in: bool,
    /// The time since the last download of the catalogue.
    pub age: Option<Duration>,
    pub area: &'a Area,
    pub knows_fee: bool,
}

/// Whether the store shows its fee and keeps a cart only for a customer.
pub fn needs_sign_in(store: StoreId) -> bool {
    // Treichel gives a cart to a visitor too.
    Account::of(store).is_some() && !matches!(store.platform(), Platform::Vtex)
}

/// The next command for a store. None means that the store is ready.
pub fn next(store: StoreId, state: &State) -> Option<String> {
    let slug = store.slug();
    if needs_sign_in(store) && !state.signed_in {
        return Some(format!("groceries login {slug}"));
    }
    if state.age.is_none_or(|age| age > FRESH) {
        return Some(format!("groceries sync {slug}"));
    }
    match store.platform() {
        Platform::Vtex if state.area.cep.is_none() => Some("groceries address --cep CEP".into()),
        Platform::WooCommerce if state.area.neighbourhood.is_none() => {
            Some("groceries address --neighbourhood NAME".into())
        }
        _ if state.knows_fee => None,
        // Both read the fee again.
        Platform::Vtex | Platform::WooCommerce => Some("groceries address".into()),
        _ => Some(format!("groceries login {slug}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_one_step_at_a_time_until_the_store_is_ready() {
        let (nowhere, home) = (
            Area::default(),
            Area {
                cep: Some("96010300".into()),
                neighbourhood: Some("Centro".into()),
            },
        );
        let (day, month) = (FRESH / 7, FRESH * 4);
        let step = |store, signed_in, age, area, knows_fee| {
            let state = State {
                signed_in,
                age,
                area,
                knows_fee,
            };
            next(store, &state).unwrap_or_else(|| "ready".into())
        };
        use StoreId::{GbMix, Nicolini, Treichel};
        for (steps, expected) in [
            (
                step(GbMix, false, None, &home, false),
                "groceries login gb-mix",
            ),
            (
                step(GbMix, true, None, &home, true),
                "groceries sync gb-mix",
            ),
            (
                step(GbMix, true, Some(month), &home, true),
                "groceries sync gb-mix",
            ),
            (
                step(GbMix, true, Some(day), &nowhere, false),
                "groceries login gb-mix",
            ),
            (step(GbMix, true, Some(day), &nowhere, true), "ready"),
            // A visitor can fill a cart there.
            (step(Treichel, false, Some(day), &home, true), "ready"),
            (
                step(Treichel, true, Some(day), &nowhere, false),
                "groceries address --cep CEP",
            ),
            (
                step(Nicolini, false, None, &nowhere, false),
                "groceries sync nicolini",
            ),
            (
                step(Nicolini, false, Some(day), &nowhere, false),
                "groceries address --neighbourhood NAME",
            ),
            (
                step(Nicolini, false, Some(day), &home, false),
                "groceries address",
            ),
        ] {
            assert_eq!(steps, expected);
        }
    }
}
