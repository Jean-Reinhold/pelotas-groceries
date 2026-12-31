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
    GbMix,
    Nicolini,
    Peruzzo,
    StokCenter,
}

impl StoreId {
    pub const ALL: [StoreId; 7] = [
        StoreId::Treichel,
        StoreId::GuanabaraDomPedro,
        StoreId::GuanabaraDAlmeida,
        StoreId::GbMix,
        StoreId::Nicolini,
        StoreId::Peruzzo,
        StoreId::StokCenter,
    ];

    /// The name in commands, file names and JSON.
    pub fn slug(self) -> &'static str {
        match self {
            StoreId::Treichel => "treichel",
            StoreId::GuanabaraDomPedro => "guanabara-dom-pedro",
            StoreId::GuanabaraDAlmeida => "guanabara-d-almeida",
            StoreId::GbMix => "gb-mix",
            StoreId::Nicolini => "nicolini",
            StoreId::Peruzzo => "peruzzo",
            StoreId::StokCenter => "stok-center",
        }
    }

    /// Whether the store gives its club prices to every customer online, also without a sign-in.
    pub fn club_is_open(self) -> bool {
        matches!(
            self,
            StoreId::GuanabaraDomPedro | StoreId::GuanabaraDAlmeida
        )
    }

    /// The name for people.
    pub fn name(self) -> &'static str {
        match self {
            StoreId::Treichel => "Treichel",
            StoreId::GuanabaraDomPedro => "Guanabara Dom Pedro",
            StoreId::GuanabaraDAlmeida => "Guanabara D. Almeida",
            StoreId::GbMix => "GB Mix",
            StoreId::Nicolini => "Nicolini",
            StoreId::Peruzzo => "Peruzzo",
            StoreId::StokCenter => "Stok Center",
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

/// A lower price for a larger quantity. Every unit then has this price.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// The smallest number of units for this price.
    pub from: u32,
    pub price: Money,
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
    /// The price of one unit in the cart, or of one kilogram when `by_weight` is true.
    /// None means that only a live read gives the price.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<Money>,
    /// The price before the offer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_price: Option<Money>,
    /// The price for members of the store's loyalty club, when it is lower.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub club_price: Option<Money>,
    /// How many units get the club price. The rest costs the normal price.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub club_limit: Option<u32>,
    /// The lower prices for larger quantities. The smallest quantity comes first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Step>,
    /// The store quotes every price per kilogram. One unit in the cart weighs `content`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_weight: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<Content>,
    /// The largest quantity that the store sells in one order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_quantity: Option<u32>,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// When the tool read the prices, in seconds since 1970.
    #[serde(default)]
    pub read_at: i64,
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
            club_limit: None,
            steps: Vec::new(),
            by_weight: false,
            max_quantity: None,
            url: url.into(),
            image: None,
            read_at: 0,
        }
    }

    /// What a number of units costs at one of the prices of this product. Rounds only once.
    pub fn cost(&self, price: Money, packs: u32) -> Money {
        match self.content.filter(|_| self.by_weight) {
            Some(weight) => {
                let micro = i128::from(price.0) * i128::from(weight.micro) * i128::from(packs);
                Money(((micro + 500_000) / 1_000_000) as i64)
            }
            None => price * packs,
        }
    }

    /// What the packs cost in total for a member of the club, or for another customer.
    pub fn total(&self, member: bool, packs: u32) -> Option<Money> {
        let price = self.price?;
        let club = self.club_price.filter(|_| member).map(|club| {
            let cheap = self.club_limit.map_or(packs, |limit| limit.min(packs));
            self.cost(club, cheap) + self.cost(price, packs - cheap)
        });
        let steps = self.steps.iter().filter(|step| step.from <= packs);
        let step = steps.map(|step| self.cost(step.price, packs)).min();
        [Some(self.cost(price, packs)), club, step]
            .into_iter()
            .flatten()
            .min()
    }

    /// The price per kilogram, liter or piece.
    pub fn unit_price(&self, member: bool) -> Option<Money> {
        let price = self.club_price.filter(|_| member).or(self.price)?;
        if self.by_weight {
            Some(price)
        } else {
            self.content?.unit_price(price)
        }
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

    #[test]
    fn rounds_the_price_of_weighed_goods_once() {
        let banana = Product {
            by_weight: true,
            content: Some(Content::new(0.1, crate::size::Unit::Kilogram)),
            price: Some(Money(898)),
            ..Product::new(StoreId::GuanabaraDomPedro, "1", "BANANA PRATA KG", "")
        };
        assert_eq!(banana.cost(Money(898), 1), Money(90));
        assert_eq!(banana.cost(Money(898), 10), Money(898));
        assert_eq!(banana.unit_price(false), Some(Money(898)));
        let milk = Product::new(StoreId::Nicolini, "2", "LEITE 1L", "");
        assert_eq!(milk.cost(Money(489), 6), Money(2934));
    }

    #[test]
    fn a_larger_quantity_gives_every_unit_the_lower_price() {
        let candy = Product {
            price: Some(Money(995)),
            steps: [(2, 799), (4, 699)]
                .map(|(from, cents)| Step {
                    from,
                    price: Money(cents),
                })
                .to_vec(),
            ..Product::new(StoreId::StokCenter, "1", "BALA 80G", "")
        };
        let total = |packs| candy.total(false, packs).unwrap().0;
        assert_eq!([1, 2, 3, 4].map(total), [995, 1598, 2397, 2796]);
        // The club price wins when it is lower.
        let club = Product {
            club_price: Some(Money(500)),
            ..candy.clone()
        };
        assert_eq!(club.total(true, 4), Some(Money(2000)));
        assert_eq!(club.total(false, 4), Some(Money(2796)));
    }

    #[test]
    fn gives_the_club_price_only_up_to_the_limit() {
        let cocoa = Product {
            price: Some(Money(998)),
            club_price: Some(Money(898)),
            club_limit: Some(3),
            ..Product::new(StoreId::GuanabaraDomPedro, "1", "ACHOCOLATADO 350G", "")
        };
        assert_eq!(
            [1, 3, 4].map(|packs| cocoa.total(true, packs).unwrap().0),
            [898, 2694, 3692]
        );
        assert_eq!(cocoa.total(false, 4), Some(Money(3992)));
        assert_eq!(
            [true, false].map(|member| cocoa.unit_price(member).unwrap().0),
            [2566, 2851]
        );
        let open = Product {
            club_limit: None,
            ..cocoa.clone()
        };
        assert_eq!(open.total(true, 10), Some(Money(8980)));
        // 11 kg of onions in units of 0.2 kg. The first 10 kg have the club price.
        let onions = Product {
            price: Some(Money(799)),
            club_price: Some(Money(699)),
            club_limit: Some(50),
            by_weight: true,
            content: Some(Content::new(0.2, crate::size::Unit::Kilogram)),
            ..cocoa
        };
        assert_eq!(onions.total(true, 55), Some(Money(6990 + 799)));
    }
}
