//! Compares what a cart line asks for with what a product is.
//!
//! A cheaper product is no saving when it is smaller, thinner or a different kind. The agent decides,
//! but the tool lists every difference that it can read, and the choice needs a reason.

use crate::{product::Product, size::Content, text::fold};
use regex::Regex;
use std::sync::LazyLock;

/// Kinds that exclude each other. The first word is the name of the kind, the others are its spellings.
const KINDS: [&[&[&str]]; 3] = [
    &[
        &["folha simples", "fs"],
        &["folha dupla", "fd", "fl dupla"],
        &["folha tripla", "ft", "fl tripla"],
    ],
    &[
        &["semidesnatado", "semi desnatado", "semi desn"],
        &["desnatado", "desn"],
        &["integral", "int"],
        &["parboilizado", "parboiliizado", "parb"],
        &["branco", "bco", "branca"],
    ],
    &[&["com gas", "c gas"], &["sem gas", "s gas"]],
];

/// Kinds that a user names when they want them. A product with one needs a line with the same one.
const SPECIAL: [&[&str]; 7] = [
    &[
        "zero lactose",
        "sem lactose",
        "zr lactose",
        "z lact",
        "s lactose",
    ],
    &["diet", "zero acucar", "sem acucar"],
    &["light"],
    &["descafeinado"],
    &[
        "para caes",
        "p caes",
        "para cao",
        "racao",
        "para gatos",
        "p gatos",
    ],
    &["organico", "organica"],
    &["leite em po", "leite po"],
];

static METERS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b([0-9]+(?:\.[0-9]+)?) ?(?:m|mt|mts|metros)\b").expect("the pattern is valid")
});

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
    if let Some(need) = Content::from_name(line).map(|need| total(need, quantity)) {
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
                .find(|spellings| has(text, spellings))
                .map(|spellings| spellings[0])
        };
        if let (Some(need), Some(got)) = (kind(&line), kind(&name))
            && need != got
        {
            found.push(format!("the line needs {need}, this is {got}"));
        }
    }
    for spellings in SPECIAL {
        match (has(&line, spellings), has(&name, spellings)) {
            (false, true) => found.push(format!(
                "this is \"{}\", and the line does not ask for that",
                spellings[0]
            )),
            (true, false) => found.push(format!(
                "the line needs \"{}\", and the product name does not say it",
                spellings[0]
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
                "needs 1 kg, this is 0,5 kg",
            ),
            (
                "leite integral 1l",
                1,
                "LEITE LV TIROL INTEGRAL ZR LACTOSE 1L",
                1,
                "zero lactose",
            ),
            (
                "leite integral 1l",
                1,
                "Leite Elegê Desnatado 1l",
                1,
                "needs integral, this is desnatado",
            ),
            (
                "leite integral 1l",
                1,
                "Leite Elegê Semi Desnatado 1l",
                1,
                "this is semidesnatado",
            ),
            (
                "arroz branco 5kg",
                1,
                "ARROZ GRINGO PARB T1 5KG",
                1,
                "this is parboilizado",
            ),
            ("arroz 5kg", 1, "ARROZ PARA CÃES FIFI 5KG", 1, "para caes"),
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
                "needs folha tripla",
            ),
            (
                "leite integral 380g",
                1,
                "LEITE PO NINHO INTEGRAL 380G",
                1,
                "leite em po",
            ),
            (
                "água sem gás 500ml",
                1,
                "AGUA COM GAS 500ML",
                1,
                "needs sem gas",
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
