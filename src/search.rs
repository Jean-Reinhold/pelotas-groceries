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

impl Index {
    /// Finds the products for a query, best first.
    pub fn search(&self, query: &str) -> Vec<Hit> {
        let asked = text::words(query);
        let count = self.products.len() as f64;
        let matches: Vec<(Matches, f64)> = asked
            .iter()
            .map(|word| {
                let found = self.matches(word);
                // Rare words say more about the product than common words.
                let weight = (1.0 + count / (1.0 + f64::from(found.products))).ln();
                let weight = if found.products == 0 {
                    weight / 2.0
                } else {
                    weight
                };
                (found, weight)
            })
            .collect();
        let total: f64 = matches.iter().map(|(_, weight)| weight).sum();

        let mut hits = Vec::new();
        for (product, keys) in self.products.iter().enumerate() {
            let (mut covered, mut head, mut has_all) = (0.0, 0.0f64, true);
            for (word, (found, weight)) in asked.iter().zip(&matches) {
                let mut best = 0.0f64;
                for (i, id) in keys.name.iter().enumerate() {
                    let pair = keys
                        .name
                        .get(i + 1)
                        .and_then(|next| found.pairs.get(&(*id, *next)));
                    let score = *pair.or(found.words.get(id)).unwrap_or(&0.0);
                    best = best.max(score);
                    // A Portuguese product name starts with what the product is.
                    head = head.max(score * [0.25, 0.1].get(i).unwrap_or(&0.0));
                }
                for id in &keys.other {
                    best = best.max(0.7 * found.words.get(id).unwrap_or(&0.0));
                }
                covered += weight * best;
                has_all &= best >= 0.5 || word == "kom";
            }
            if covered > 0.0 && covered >= 0.3 * total {
                let long_name = keys.name.len().min(12) as f64 * 0.008;
                // Stores list popular products first, so the position breaks ties.
                let position = 0.05 * (product + 1) as f64 / count;
                hits.push(Hit {
                    product,
                    score: covered / total + head - long_name - position,
                    has_all,
                });
            }
        }
        hits.sort_by(|a, b| b.score.total_cmp(&a.score));
        hits
    }
}

/// The words of the index that can stand for one word of the query, with a score up to 1.
#[derive(Default)]
struct Matches {
    words: HashMap<u32, f64>,
    /// Two neighbours that the query writes as one word: "cocacola" finds "coca cola".
    pairs: HashMap<(u32, u32), f64>,
    products: u32,
}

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
            for (id, _) in words().filter(|(_, w)| w.len() > asked.len() && w.starts_with(asked)) {
                add(&mut found, id, 0.85);
            }
        }
        // "TRAD" and "PARB" are short for "tradicional" and "parboilizado". They count, but never as a full match.
        if asked.len() >= 6 {
            for (id, word) in words().filter(|(_, w)| w.len() >= 3 && w.len() < asked.len()) {
                if asked.starts_with(word.as_str()) {
                    found.words.insert(id, 0.45);
                }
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

    #[test]
    fn puts_the_right_product_first() {
        let products = [
            (
                "Café Torrado E Moído Tradicional Melitta 500g",
                "Melitta Cafés",
            ),
            ("Chocolate Ao Leite Nestlé 90g", "Nestlé Chocolates"),
            ("Leite Uht Elegê Integral 1l", "Elegê Leites"),
            ("Shampoo Seda Ceramidas 325ml", "Seda Shampoos"),
            (
                "Refrigerante Coca Cola Original Pet 2,5 Litros",
                "Coca Cola Refrigerantes",
            ),
            (
                "Papel Higiênico Mili Folha Dupla Com 12 Rolos",
                "Mili Papel Higiênico",
            ),
            ("Água Mineral Fonte Ilha Com Gás 500ml", "Fonte Ilha Águas"),
            (
                "Água Mineral Fonte Ilha Sem Gás Pet 500ml",
                "Fonte Ilha Águas",
            ),
            ("Pão De Forma Seven Boys 450g", "Seven Boys Pães"),
            (
                "Queijo Mussarela Fatiado Santa Clara 150g",
                "Santa Clara Queijos",
            ),
            ("Molho De Tomate Fugini 300g", "Fugini Molhos"),
            ("Tomate Italiano Kg", "Flv Tomate"),
            (
                "Alimento Pedigree Para Cães Sabor Carne 900g",
                "Pedigree Cães",
            ),
            ("Bergamota Ponkan Aprox. 1kg", "Flv Frutas"),
        ];
        let index = Index::new(products);
        let cases = [
            ("cafe melita", 1, true),
            ("CAFÉ MELLITA 500 g", 1, true),
            ("leite", 3, true),
            ("leite integral 1 litro", 3, true),
            ("leite integral 1000ml", 3, true),
            ("xampu", 4, true),
            ("champu ceda", 4, true),
            ("cocacola 2,5l", 5, true),
            ("refri coca", 5, true),
            ("papel igienico", 6, true),
            ("papel hijienico duplo", 6, true),
            ("agua sem gas", 8, true),
            ("agua com gas", 7, true),
            ("pães", 9, true),
            ("quejo musarela", 10, true),
            ("tomates", 12, true),
            ("begramota", 14, true),
            ("carne para churrasco", 13, false),
        ];
        for (query, line, has_all) in cases {
            let best = index
                .search(query)
                .first()
                .map(|hit| (hit.product + 1, hit.has_all));
            assert_eq!(best, Some((line, has_all)), "{query}");
        }
        assert_eq!(index.search("zzxxqq \\n"), []);
        assert_eq!(index.search(""), []);
    }

    #[test]
    fn a_short_form_ranks_higher_but_is_no_full_match() {
        let index = Index::new([
            ("CAFE PO MELITTA 500G SAB FAZENDA", ""),
            ("CAFE PO MELITTA 500G TRAD", ""),
            ("CAFE TRADICIONAL PILAO", ""),
        ]);
        let hits = index.search("café melitta tradicional 500g");
        assert_eq!((hits[0].product, hits[0].has_all), (1, false));
    }
}
