//! Collects products that could fit a cart line. The agent makes the decision.
//!
//! The list is wide on purpose: a wrong product costs the agent one glance, a missing one costs the user money.

use crate::{
    catalog::Catalog,
    db::Db,
    error::Result,
    product::{Product, StoreId},
};
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Match {
    /// The name has every word of the query.
    AllWords,
    /// The barcode equals the barcode of a product that has every word.
    Barcode,
    SomeWords,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Candidate {
    #[serde(rename = "match")]
    pub kind: Match,
    #[serde(flatten)]
    pub product: Product,
}

/// Finds up to `limit` products per catalogue for one query, best first.
pub fn find(
    db: &Db,
    catalogs: &BTreeMap<StoreId, Catalog>,
    query: &str,
    limit: usize,
) -> Result<BTreeMap<StoreId, Vec<Candidate>>> {
    let mut found: BTreeMap<StoreId, Vec<Candidate>> = BTreeMap::new();
    let mut eans = HashSet::new();
    for (store, catalog) in catalogs {
        let list: Vec<Candidate> = catalog
            .search(query)
            .take(limit * 3)
            .map(|hit| Candidate {
                kind: if hit.has_all {
                    Match::AllWords
                } else {
                    Match::SomeWords
                },
                product: hit.product.clone(),
            })
            .collect();
        eans.extend(
            list.iter()
                .filter(|c| c.kind == Match::AllWords)
                .filter_map(|c| c.product.ean.clone()),
        );
        found.insert(*store, list);
    }
    // A store can use a name that the search does not connect with the query. The barcode still does.
    for ean in eans {
        for product in db.with_ean(&ean)? {
            let Some(list) = found.get_mut(&product.store) else {
                continue;
            };
            match list.iter_mut().find(|c| c.product.sku == product.sku) {
                Some(known) if known.kind == Match::SomeWords => known.kind = Match::Barcode,
                Some(_) => {}
                None => list.push(Candidate {
                    kind: Match::Barcode,
                    product,
                }),
            }
        }
    }
    for list in found.values_mut() {
        // The shop does not sell a product without a live price today, so these come last.
        list.sort_by_key(|candidate| (candidate.product.price.is_none(), candidate.kind as u8));
        list.truncate(limit.max(1));
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_typos_partial_names_and_equal_barcodes() {
        let db = Db::in_memory().unwrap();
        let product = |store, sku: &str, name: &str, ean: &str| Product {
            ean: (!ean.is_empty()).then(|| ean.to_string()),
            ..Product::new(store, sku, name, "")
        };
        use StoreId::{Nicolini, Peruzzo, Treichel};
        db.save_catalog(
            Treichel,
            &[
                product(
                    Treichel,
                    "1",
                    "Leite Uht Elegê Integral 1l",
                    "7891097000010",
                ),
                product(Treichel, "2", "Arroz Camil 5kg", ""),
            ],
        )
        .unwrap();
        db.save_catalog(
            Nicolini,
            &[
                product(Nicolini, "7", "LTE LV ELEGE INT 1000ML", "7891097000010"),
                product(Nicolini, "8", "LEITE PO NINHO INTEGRAL 380G", ""),
            ],
        )
        .unwrap();
        db.save_catalog(Peruzzo, &[product(Peruzzo, "3", "SABAO EM PO OMO 1KG", "")])
            .unwrap();
        let catalogs = [Treichel, Nicolini, Peruzzo]
            .map(|s| (s, Catalog::new(db.catalog(s).unwrap())))
            .into();

        let found = find(&db, &catalogs, "leite integal 1 litro", 5).unwrap();
        let summary = |store| {
            found[&store]
                .iter()
                .map(|c| (c.product.sku.as_str(), c.kind))
                .collect::<Vec<_>>()
        };
        assert_eq!(summary(Treichel), [("1", Match::AllWords)]);
        assert_eq!(
            summary(Nicolini),
            [("7", Match::Barcode), ("8", Match::SomeWords)]
        );
        assert_eq!(summary(Peruzzo), []);
    }
}
