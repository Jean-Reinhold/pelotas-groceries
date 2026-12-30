//! Fuzzy product search. Finds names with typos, joined words and other spellings.

use crate::text;
use std::collections::{HashMap, HashSet};

/// The search keys of a list of products. Products keep the position that they had in the list.
#[derive(Default)]
pub struct Index {
    ids: HashMap<String, u32>,
    words: Vec<String>,
    /// The number of products that have each word.
    products_with: Vec<u32>,
    products: Vec<Keys>,
    pairs: HashSet<(u32, u32)>,
}

struct Keys {
    name: Vec<u32>,
    other: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// The position of the product in the list.
    pub product: usize,
    pub score: f64,
    /// The product has every word of the query.
    pub has_all: bool,
}

impl Index {
    /// Builds the index from the name of each product and its other words, such as brand and category.
    pub fn new<'a>(products: impl IntoIterator<Item = (&'a str, &'a str)>) -> Index {
        let mut index = Index::default();
        for (name, other) in products {
            let keys = Keys {
                name: index.intern(name),
                other: index.intern(other),
            };
            index
                .pairs
                .extend(keys.name.windows(2).map(|w| (w[0], w[1])));
            for &id in keys.name.iter().chain(&keys.other).collect::<HashSet<_>>() {
                index.products_with[id as usize] += 1;
            }
            index.products.push(keys);
        }
        index
    }

    fn intern(&mut self, text: &str) -> Vec<u32> {
        text::words(text)
            .into_iter()
            .map(|word| {
                *self.ids.entry(word).or_insert_with_key(|word| {
                    self.words.push(word.clone());
                    self.products_with.push(0);
                    self.words.len() as u32 - 1
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_each_word_once_per_product() {
        let index = Index::new([("Leite Leite Integral", "leite"), ("Doce de Leite", "")]);
        let count = |word: &str| index.products_with[index.ids[word] as usize];
        assert_eq!((count("lete"), count("integral")), (2, 1));
    }
}
