//! Reads the package content from a product name, to compare packages of different sizes.

use crate::money::Money;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Unit {
    #[serde(rename = "kg")]
    Kilogram,
    #[serde(rename = "l")]
    Liter,
    #[serde(rename = "un")]
    Piece,
}

impl Unit {
    pub fn symbol(self) -> &'static str {
        match self {
            Unit::Kilogram => "kg",
            Unit::Liter => "l",
            Unit::Piece => "un",
        }
    }
}

/// An amount in millionths of its unit, so that sizes compare exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Content {
    pub micro: u64,
    pub unit: Unit,
}

impl Content {
    pub fn new(amount: f64, unit: Unit) -> Content {
        Content {
            micro: (amount * 1e6).round() as u64,
            unit,
        }
    }

    pub fn amount(self) -> f64 {
        self.micro as f64 / 1e6
    }

    /// The price of one kilogram, liter or piece.
    pub fn unit_price(self, package: Money) -> Option<Money> {
        (self.micro > 0).then(|| Money((package.0 as f64 / self.amount()).round() as i64))
    }

    /// Reads a product name. Returns None when the size is missing or not clear.
    ///
    /// The larger number wins in "Leve 12 Pague 11". A size plus a count can mean either
    /// the total or one piece, so it gives None.
    pub fn from_name(name: &str) -> Option<Content> {
        if THOUSANDS.is_match(name) || KIT.is_match(name) {
            return None;
        }
        let deal = DEAL.is_match(name);
        let counts: Vec<u64> = COUNT
            .captures_iter(name)
            .filter_map(|c| c.get(1).or(c.get(2)).or(c.get(3)))
            .chain(DEAL_COUNT.captures_iter(name).filter_map(|c| c.get(1)))
            .filter_map(|m| m.as_str().parse().ok())
            .collect();
        let sizes: Vec<Content> = SIZE
            .captures_iter(name)
            .filter_map(|c| {
                let times: f64 = c.get(1).map_or(Some(1.0), |m| m.as_str().parse().ok())?;
                let amount: f64 = c[2].replace(',', ".").parse().ok()?;
                let unit = c[3].to_ascii_lowercase();
                let factor = if unit == "kg" || unit.starts_with('l') {
                    1.0
                } else {
                    0.001
                };
                let unit = if unit == "ml" || unit.starts_with('l') {
                    Unit::Liter
                } else {
                    Unit::Kilogram
                };
                Some(Content::new(times * amount * factor, unit))
            })
            .collect();

        if let Some(first) = sizes.first() {
            let same_unit = sizes.iter().all(|s| s.unit == first.unit);
            let same_size = sizes.iter().all(|s| s == first);
            if counts.iter().any(|c| *c > 1) || !same_unit || !(same_size || deal) {
                return None;
            }
            return sizes.into_iter().max_by_key(|s| s.micro);
        }
        let most = *counts.iter().max()?;
        (deal || counts.iter().all(|c| *c == most)).then(|| Content::new(most as f64, Unit::Piece))
    }
}

impl std::fmt::Display for Content {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} {}", self.amount(), self.unit.symbol())
    }
}

/// How many units of one size are in an amount. The small number corrects 1.2 kg / 0.1 kg, which gives 11.999.
pub fn whole_units(amount: f64, unit: f64) -> f64 {
    (amount / unit + 0.0001).floor()
}

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("the pattern is valid")
}

static SIZE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)(?:([0-9]+) ?x ?)?([0-9]+(?:[.,][0-9]+)?) ?(kg|gramas|gr|g|ml|litros|litro|lt|l)\b",
    )
});
static COUNT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)([0-9]+) ?(?:unidades|unidade|unid|un|u|rolos|rolo|rl|cápsulas|sachês|folhas|pares|fraldas)\b|\bc/? ?([0-9]+)\b|\b([0-9]+) ?x ?[0-9]+ ?m\b",
    )
});
/// "Leve 12 Pague 11 Rolos", "Lv4 Pg3" and "L12 P11" give the first number.
static DEAL_COUNT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)\b(?:leve|lv|l)[ .]?([0-9]+) ?(?:unidades|unid|un|rolos)? ?(?:pague|pg|p)[ .]?[0-9]",
    )
});
static DEAL: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i)\b(?:leve|lv|l[ .]?[0-9]+ ?p[ .]?[0-9])(?:[^a-z]|$)"));
/// "Kit 3 pacotes de 500g" and "1 L com 12" have a size that is not the size of the whole package.
static KIT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)\b(?:kit|combo|fardo)\b|\b[0-9]+ ?(?:pacotes|caixas|garrafas|latas|frascos|potes)\b|(?:kg|g|ml|l) com [0-9]+$",
    )
});
/// "1.000" can be one or one thousand.
static THOUSANDS: LazyLock<Regex> = LazyLock::new(|| pattern(r"[0-9]\.[0-9]{3}"));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_content_from_names() {
        let kg = |n| Some(Content::new(n, Unit::Kilogram));
        let l = |n| Some(Content::new(n, Unit::Liter));
        let un = |n| Some(Content::new(n, Unit::Piece));
        let cases = [
            ("Café Torrado E Moído Tradicional Melitta 500g", kg(0.5)),
            ("Lava Roupas Em Pó Brilhante Pacote 2,4kg", kg(2.4)),
            ("Refrigerante Coca Cola Original Pet 2,5 Litros", l(2.5)),
            ("Cerveja Amstel Lager 12x350ml", l(4.2)),
            ("Café Solúvel Em Pó Lata Leve 200g Pague 190g", kg(0.2)),
            (
                "Papel Higiênico Alphes 60 Metros Leve 12 Rolos Pague 11 Rolos",
                un(12.0),
            ),
            (
                "Papel Higiênico Familiar 30 Metros Leve 12 Pague 11 Rolos",
                un(12.0),
            ),
            ("Papel Higiênico Tenderly Folha Dupla 30m L12 P11", un(12.0)),
            (
                "Aparelho Barbear Gillette Prestobarba Ultra3 Lv4 Pg3",
                un(4.0),
            ),
            ("Shampoo Clear Men Leve 400ml Pague 330ml", l(0.4)),
            ("Limpador Uau Requinte Leve1l Pague 800ml", l(1.0)),
            ("Fio Dental Condor Menta 50m Pague 25 Leve 50", None),
            ("Ovos De Galinha Granja Pelotense Brancos C/30", un(30.0)),
            ("Guardanapo De Papel Bob 20x23cm C50", un(50.0)),
            ("Café Cápsula Melitta 53g Contém 10 Unidades", None),
            ("Ventilador Cadence Vtr420 220v", None),
            // Names from Guanabara and Nicolini.
            ("PAPEL HIG DOBLE FD 30MT 12U", un(12.0)),
            ("PAPEL HIG DUETTO NEUTRO FD 12X30M", un(12.0)),
            (
                "PAPEL HIGIÊNICO DOBLE FOLHA DUPLA NEUTRO C/12 RL 30M",
                un(12.0),
            ),
            ("Café Moído Tradicional Melitta Kit 3 Pacotes de 500g", None),
            ("Leite UHT Integral Lider 1 L com 12", None),
            ("KIT DET PO OMO 1,6KG+AMAC COMFORT 500ML", None),
            ("LEITE PÓ CCGL INTEGRAL SACHET 1KG", kg(1.0)),
            ("LEITE PO NINHO FORT INTEGRAL LT 380G", kg(0.38)),
        ];
        for (name, content) in cases {
            assert_eq!(Content::from_name(name), content, "{name}");
        }
    }

    #[test]
    fn compares_packages_by_unit_price() {
        let half_kilo = Content::new(0.5, Unit::Kilogram);
        assert_eq!(half_kilo.unit_price(Money(1290)), Some(Money(2580)));
        assert_eq!(Content::new(0.0, Unit::Piece).unit_price(Money(1290)), None);
    }
}
