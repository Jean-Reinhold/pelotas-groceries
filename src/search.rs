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
#[allow(dead_code)] // Used by the query in the next change.
/// The words of the index that can stand for one word of the query, with a score up to 1.
#[derive(Default)]
struct Matches {
    words: HashMap<u32, f64>,
    /// Two neighbours that the query writes as one word: "cocacola" finds "coca cola".
    pairs: HashMap<(u32, u32), f64>,
    products: u32,
}

#[allow(dead_code)]
impl Index {
    fn matches(&self, asked: &str) -> Matches {
        let mut found = Matches::default();
        let add = |found: &mut Matches, id: u32, score: f64| {
            found.words.insert(id, score);
            found.products += self.products_with[id as usize];
        };
        if let Some(&id) = self.ids.get(asked) {
            add(&mut found, id, 1.0);
        }
        if !asked.starts_with(|c: char| c.is_ascii_lowercase()) {
            return found;
        }
        let words = || (0u32..).zip(&self.words);
        if asked.len() >= 4 {
            for (id, word) in words().filter(|(_, w)| w.len() > asked.len() && w.starts_with(asked))
            {
                add(&mut found, id, 0.85);
            }
        }
        if found.products > 0 {
            return found;
        }
        for &(a, b) in &self.pairs {
            let (first, second) = (&self.words[a as usize], &self.words[b as usize]);
            if first.len() + second.len() == asked.len()
                && asked.starts_with(first)
                && asked.ends_with(second)
            {
                found.pairs.insert((a, b), 0.95);
                found.products += 1;
            }
        }
        if found.products > 0 || asked.len() < 4 {
            return found;
        }
        let limit = match asked.len() {
            ..6 => 1,
            6..9 => 2,
            _ => 3,
        };
        for (id, word) in words() {
            if word.len() < 3 || !word.starts_with(|c: char| c.is_ascii_lowercase()) {
                continue;
            }
            let Some(edits) = distance(asked, word, limit) else {
                continue;
            };
            if edits <= 1 || word.as_bytes()[0] == asked.as_bytes()[0] {
                add(
                    &mut found,
                    id,
                    1.0 - edits as f64 / word.len().max(asked.len()) as f64,
                );
            }
        }
        found
    }
}

/// The edit distance, with two swapped neighbours as one edit. Returns None above the limit.
fn distance(a: &str, b: &str, limit: usize) -> Option<usize> {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len().abs_diff(b.len()) > limit {
        return None;
    }
    let mut before = vec![0; b.len() + 1];
    let mut last: Vec<usize> = (0..=b.len()).collect();
    let mut row = last.clone();
    for i in 1..=a.len() {
        row[0] = i;
        for j in 1..=b.len() {
            let changed = usize::from(a[i - 1] != b[j - 1]);
            row[j] = (last[j - 1] + changed).min(last[j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                row[j] = row[j].min(before[j - 2] + 1);
            }
        }
        if row.iter().all(|edits| *edits > limit) {
            return None;
        }
        std::mem::swap(&mut before, &mut last);
        std::mem::swap(&mut last, &mut row);
    }
    Some(last[b.len()]).filter(|edits| *edits <= limit)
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

    #[test]
    fn counts_edits_up_to_the_limit() {
        assert_eq!(distance("bergamota", "begramota", 2), Some(1));
        assert_eq!(distance("kexo", "keso", 1), Some(1));
        assert_eq!(distance("arros", "arros", 1), Some(0));
        assert_eq!(distance("carne", "karvao", 2), None);
        assert_eq!(distance("leite", "l", 2), None);
    }

    #[test]
    fn finds_the_words_that_a_query_word_can_mean() {
        let index = Index::new([
            ("Coca Cola", ""),
            ("Refrigerante Sprite", ""),
            ("Bergamota", ""),
        ]);
        assert_eq!(index.matches("kokakola").pairs.len(), 1);
        assert_eq!(
            index
                .matches("refri")
                .words
                .values()
                .copied()
                .collect::<Vec<_>>(),
            [0.85]
        );
        assert_eq!(index.matches("begramota").products, 1);
        assert_eq!(index.matches("sabonete").products, 0);
    }
}
