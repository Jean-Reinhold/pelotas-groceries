//! Compares what a cart line asks for with what a product is.
//!
//! A cheaper product is no saving when it is smaller, thinner or a different kind. The agent decides,
//! but the tool lists every difference that it can read, and the choice needs a reason.

use crate::{
    product::Product,
    size::{Content, Unit},
    text::fold,
};
use regex::Regex;
use std::sync::LazyLock;

/// A kind of product: its English name for messages, and its spellings in the names of the stores.
type Kind = (&'static str, &'static [&'static str]);

/// Kinds that exclude each other.
const KINDS: [&[Kind]; 3] = [
    &[
        ("1-ply", &["folha simples", "fs"]),
        ("2-ply", &["folha dupla", "fd", "fl dupla"]),
        ("3-ply", &["folha tripla", "ft", "fl tripla"]),
    ],
    &[
        (
            "semi-skimmed",
            &["semidesnatado", "semi desnatado", "semi desn"],
        ),
        ("skimmed", &["desnatado", "desn"]),
        ("whole", &["integral", "int"]),
        ("parboiled", &["parboilizado", "parboiliizado", "parb"]),
        ("white", &["branco", "bco", "branca"]),
    ],
    &[
        ("sparkling", &["com gas", "c gas"]),
        ("still", &["sem gas", "s gas"]),
    ],
];

/// Kinds that a user names when they want them. A product with one needs a line with the same one.
const SPECIAL: [Kind; 7] = [
    (
        "lactose-free",
        &[
            "zero lactose",
            "sem lactose",
            "zr lactose",
            "z lact",
            "s lactose",
        ],
    ),
    ("sugar-free", &["diet", "zero acucar", "sem acucar"]),
    ("light", &["light"]),
    ("decaffeinated", &["descafeinado"]),
    (
        "for pets",
        &[
            "para caes",
            "p caes",
            "para cao",
            "racao",
            "para gatos",
            "p gatos",
        ],
    ),
    ("organic", &["organico", "organica"]),
    ("milk powder", &["leite em po", "leite po"]),
];

static METERS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b([0-9]+(?:\.[0-9]+)?) ?(?:m|mt|mts|metros)\b").expect("the pattern is valid")
});

/// "banana kg" asks for one kilogram, because the stores name the goods that they weigh like this.
static KILOGRAM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)[^0-9 ] +kg$").expect("the pattern is valid"));

/// Puts one space around every word, so that a search for " int " does not find "pinta".
fn plain(name: &str) -> String {
    format!(
        " {} ",
        fold(name).split_whitespace().collect::<Vec<_>>().join(" ")
    )
}

fn has(text: &str, spellings: &[&str]) -> bool {
    spellings
        .iter()
        .any(|spelling| text.contains(&format!(" {spelling} ")))
}

/// The length of one roll in meters.
pub fn meters(name: &str) -> Option<f64> {
    METERS.captures(&fold(name))?[1].parse().ok()
}

fn total(content: Content, packs: u32) -> Content {
    Content {
        micro: content.micro * u64::from(packs),
        ..content
    }
}

/// Every difference between a line and a product that the names show. An empty list means that none is visible.
pub fn differences(line: &str, quantity: u32, product: &Product, packs: u32) -> Vec<String> {
    let mut found = Vec::new();
    let kilogram = || (KILOGRAM.is_match(line)).then(|| Content::new(1.0, Unit::Kilogram));
    let need = Content::from_name(line).or_else(kilogram);
    if let Some(need) = need.map(|need| total(need, quantity)) {
        match product.content.map(|content| total(content, packs)) {
            Some(got) if got == need => {}
            Some(got) => found.push(format!("the line needs {need}, this is {got}")),
            None => found.push(format!(
                "the line needs {need}, and the product name does not give a clear size"
            )),
        }
    }
    if let Some(need) = meters(line) {
        match meters(&product.name) {
            Some(got) if got == need => {}
            Some(got) => found.push(format!(
                "the line needs {need} m per roll, this has {got} m"
            )),
            None => found.push(format!(
                "the line needs {need} m per roll, and the product name gives no length"
            )),
        }
    }
    let (line, name) = (plain(line), plain(&product.name));
    for kinds in KINDS {
        let kind = |text: &str| {
            kinds
                .iter()
                .find(|(_, spellings)| has(text, spellings))
                .map(|(label, _)| *label)
        };
        if let (Some(need), Some(got)) = (kind(&line), kind(&name))
            && need != got
        {
            found.push(format!("the line needs {need}, this is {got}"));
        }
    }
    for (label, spellings) in SPECIAL {
        match (has(&line, spellings), has(&name, spellings)) {
            (false, true) => found.push(format!(
                "this is {label}, and the line does not ask for that"
            )),
            (true, false) => found.push(format!(
                "the line needs {label}, and the product name does not say it"
            )),
            _ => {}
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::product::StoreId;

    fn check(line: &str, quantity: u32, product: &str, packs: u32) -> Vec<String> {
        differences(
            line,
            quantity,
            &Product::new(StoreId::Nicolini, "1", product, ""),
            packs,
        )
    }

    #[test]
    fn accepts_the_same_product_with_another_name() {
        for (line, quantity, product, packs) in [
            (
                "leite integral 1l",
                12,
                "LEITE LV SANTA CLARA INTEGRAL 1L",
                12,
            ),
            (
                "café melitta tradicional 1kg",
                1,
                "CAFE MELITTA TM TRAD 500G",
                2,
            ),
            ("arroz branco 5kg", 2, "ARROZ TORDILHO BCO T1 5KG", 2),
            (
                "papel higiênico folha dupla 30m 12 rolos",
                1,
                "Papel Higiênico Bob Folha Dupla 30 Metros Leve 12 Rolos Pague 11 Rolos",
                1,
            ),
            ("café 500g", 1, "CAFE PÓ MELITTA TRADICIONAL VÁCUO 500G", 1),
            (
                "água sem gás 500ml",
                6,
                "AGUA MINERAL SARANDI S/GAS 500ML",
                6,
            ),
            ("banana prata kg", 2, "BANANA PRATA 1KG", 2),
        ] {
            assert_eq!(
                check(line, quantity, product, packs),
                Vec::<String>::new(),
                "{line} and {product}"
            );
        }
    }

    #[test]
    fn finds_every_difference() {
        for (line, quantity, product, packs, expected) in [
            (
                "café 500g",
                2,
                "CAFE MELITTA 250G",
                2,
                "needs 1 kg, this is 0.5 kg",
            ),
            (
                "banana prata kg",
                2,
                "BANANA PRATA 1KG",
                1,
                "needs 2 kg, this is 1 kg",
            ),
            (
                "leite integral 1l",
                1,
                "LEITE LV TIROL INTEGRAL ZR LACTOSE 1L",
                1,
                "lactose-free",
            ),
            (
                "leite integral 1l",
                1,
                "Leite Elegê Desnatado 1l",
                1,
                "needs whole, this is skimmed",
            ),
            (
                "leite integral 1l",
                1,
                "Leite Elegê Semi Desnatado 1l",
                1,
                "this is semi-skimmed",
            ),
            (
                "arroz branco 5kg",
                1,
                "ARROZ GRINGO PARB T1 5KG",
                1,
                "this is parboiled",
            ),
            ("arroz 5kg", 1, "ARROZ PARA CÃES FIFI 5KG", 1, "for pets"),
            (
                "papel higiênico folha dupla 30m 12 rolos",
                1,
                "Papel Higiênico Florax 20 Metros Folha Dupla Com 12 Rolos",
                1,
                "this has 20 m",
            ),
            (
                "papel higiênico folha tripla 12 rolos",
                1,
                "PAPEL HIG FD 12 ROLOS",
                1,
                "needs 3-ply",
            ),
            (
                "leite integral 380g",
                1,
                "LEITE PO NINHO INTEGRAL 380G",
                1,
                "milk powder",
            ),
            (
                "água sem gás 500ml",
                1,
                "AGUA COM GAS 500ML",
                1,
                "needs still",
            ),
            (
                "leite 1l",
                1,
                "Óleo Kit com 3 Unidades 900ml",
                1,
                "clear size",
            ),
        ] {
            let found = check(line, quantity, product, packs);
            assert!(
                found.iter().any(|text| text.contains(expected)),
                "{line} and {product}: {found:?}"
            );
        }
    }
}
