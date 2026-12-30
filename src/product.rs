//! One product as every store describes it after its adapter read it.

use crate::{money::Money, size::Content};
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StoreId {
    Treichel,
    GuanabaraDomPedro,
    GuanabaraDAlmeida,
    Nicolini,
    Peruzzo,
    Amazon,
}

impl StoreId {
    pub const ALL: [StoreId; 6] = [
        StoreId::Treichel,
        StoreId::GuanabaraDomPedro,
        StoreId::GuanabaraDAlmeida,
        StoreId::Nicolini,
        StoreId::Peruzzo,
        StoreId::Amazon,
    ];

    /// The name in commands, file names and JSON.
    pub fn slug(self) -> &'static str {
        match self {
            StoreId::Treichel => "treichel",
            StoreId::GuanabaraDomPedro => "guanabara-dom-pedro",
            StoreId::GuanabaraDAlmeida => "guanabara-d-almeida",
            StoreId::Nicolini => "nicolini",
            StoreId::Peruzzo => "peruzzo",
            StoreId::Amazon => "amazon",
        }
    }

    /// The store shows prices only in a browser, one search at a time.
    pub fn is_live(self) -> bool {
        matches!(
            self,
            StoreId::GuanabaraDomPedro | StoreId::GuanabaraDAlmeida | StoreId::Amazon
        )
    }

    /// The name for people.
    pub fn name(self) -> &'static str {
        match self {
            StoreId::Treichel => "Treichel",
            StoreId::GuanabaraDomPedro => "Guanabara Dom Pedro",
            StoreId::GuanabaraDAlmeida => "Guanabara D. Almeida",
            StoreId::Nicolini => "Nicolini",
            StoreId::Peruzzo => "Peruzzo",
            StoreId::Amazon => "Amazon",
        }
    }
}

impl fmt::Display for StoreId {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.pad(self.name())
    }
}

impl FromStr for StoreId {
    type Err = String;
    fn from_str(text: &str) -> Result<StoreId, String> {
        StoreId::ALL
            .into_iter()
            .find(|store| store.slug() == text)
            .ok_or_else(|| {
                format!(
                    "unknown store '{text}'. Use {}",
                    StoreId::ALL.map(StoreId::slug).join(", ")
                )
            })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Product {
    pub store: StoreId,
    /// The ID that the store's cart uses.
    pub sku: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brand: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// The barcode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ean: Option<String>,
    /// The price of one unit in the cart. None means that only a live read gives the price.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<Money>,
    /// The price before the offer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_price: Option<Money>,
    /// The price for members of the store's loyalty club, when it is lower.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub club_price: Option<Money>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<Content>,
    /// The largest quantity that the store sells in one order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_quantity: Option<u32>,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

impl Product {
    /// A product with only the fields that every store gives. The name sets the content.
    pub fn new(
        store: StoreId,
        sku: impl Into<String>,
        name: impl Into<String>,
        url: impl Into<String>,
    ) -> Product {
        let name = name.into();
        Product {
            store,
            sku: sku.into(),
            content: Content::from_name(&name),
            name,
            brand: None,
            category: None,
            ean: None,
            price: None,
            list_price: None,
            club_price: None,
            max_quantity: None,
            url: url.into(),
            image: None,
        }
    }

    /// The price per kilogram, liter or piece.
    pub fn unit_price(&self) -> Option<Money> {
        self.content?.unit_price(self.price?)
    }

    /// The discount in whole percent, when the product is on offer.
    pub fn discount(&self) -> Option<u8> {
        let (price, list) = (self.price?, self.list_price?);
        (list > price && list > Money::ZERO)
            .then(|| ((list - price).0 as f64 / list.0 as f64 * 100.0).round() as u8)
    }
}

/// Keeps a barcode only when its check digit is correct. Stores also put internal codes in this field.
pub fn valid_ean(code: &str) -> Option<String> {
    let code = code.trim();
    if !matches!(code.len(), 8 | 12 | 13 | 14) || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let sum: u32 = code
        .bytes()
        .rev()
        .enumerate()
        .map(|(i, b)| u32::from(b - b'0') * if i % 2 == 1 { 3 } else { 1 })
        .sum();
    let code = code.trim_start_matches('0');
    (sum.is_multiple_of(10) && !code.is_empty()).then(|| code.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_names_survive_a_round_trip() {
        for store in StoreId::ALL {
            assert_eq!(store.slug().parse(), Ok(store));
            assert_eq!(
                serde_json::to_string(&store).unwrap(),
                format!("\"{}\"", store.slug())
            );
        }
        assert!(
            "bistek"
                .parse::<StoreId>()
                .unwrap_err()
                .contains("treichel, ")
        );
    }

    #[test]
    fn keeps_only_real_barcodes() {
        assert_eq!(valid_ean("7891000325858").as_deref(), Some("7891000325858"));
        assert_eq!(
            valid_ean("07891000325858").as_deref(),
            Some("7891000325858")
        );
        assert_eq!(valid_ean("7891000325857"), None);
        assert_eq!(valid_ean("33557"), None);
        assert_eq!(valid_ean("0000000000000"), None);
    }
}
