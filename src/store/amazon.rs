//! Amazon.com.br. A visible Chrome window opens the search page, as Amazon has no public price API.

use super::{LiveSource, url_part};
use crate::{
    browser::Browser,
    error::{Error, Result},
    money::Money,
    product::{Product, StoreId},
};
use serde::Deserialize;
use std::time::Duration;

pub struct Amazon<'a> {
    pub browser: &'a mut Browser,
}

#[derive(Deserialize)]
struct Card {
    asin: String,
    name: String,
    price: String,
    old_price: Option<String>,
    image: Option<String>,
}

/// Gives null while the page loads, "check" when Amazon asks for a human, and otherwise the products.
const READ_PAGE: &str = r#"(() => {
    if (document.querySelector('form[action*="validateCaptcha"], #captchacharacters')) return 'check'
    if (document.readyState !== 'complete') return null
    const cards = [...document.querySelectorAll('[data-component-type="s-search-result"][data-asin]')]
    if (!cards.length && !document.querySelector('.s-main-slot, .s-no-outline')) return null
    return JSON.stringify(cards.map(card => ({
        asin: card.dataset.asin,
        name: [...card.querySelectorAll('h2')].map(h => h.innerText.trim()).join(' '),
        price: card.querySelector('.a-price:not([data-a-strike]) .a-offscreen')?.textContent ?? '',
        old_price: card.querySelector('.a-price[data-a-strike] .a-offscreen')?.textContent ?? null,
        image: card.querySelector('img.s-image')?.src ?? null,
    })))
})()"#;

fn products(json: &str) -> Result<Vec<Product>> {
    let cards: Vec<Card> = serde_json::from_str(json)
        .map_err(|e| Error::data(format!("cannot read the Amazon search: {e}")))?;
    let product = |card: Card| {
        let price = Money::parse(&card.price)?;
        let url = format!("https://www.amazon.com.br/dp/{}", card.asin);
        Some(Product {
            price: Some(price),
            list_price: card
                .old_price
                .as_deref()
                .and_then(Money::parse)
                .filter(|old| *old > price),
            image: card.image,
            ..Product::new(StoreId::Amazon, card.asin, card.name, url)
        })
    };
    Ok(cards
        .into_iter()
        .filter(|card| !card.asin.is_empty() && !card.name.is_empty())
        .filter_map(product)
        .collect())
}

impl LiveSource for Amazon<'_> {
    fn search(&mut self, query: &str) -> Result<Vec<Product>> {
        self.browser.go(&format!(
            "https://www.amazon.com.br/s?k={}",
            url_part(query)
        ))?;
        match self.browser.wait_for(READ_PAGE, Duration::from_secs(20))? {
            Some(answer) if answer == "check" => Err(Error::input(
                "Amazon asks for a check that you are human. Answer it in the Chrome window, then search again",
            )),
            Some(answer) => products(answer.as_str().unwrap_or_default()),
            None => Err(Error::Network {
                host: "Amazon".into(),
                reason: "no search result after 20 seconds".into(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_search_cards() {
        let found = products(
            r#"[{"asin":"B0182A2A0M","name":"Café Extraforte Melitta Vácuo 500g","price":"R$ 21,89","old_price":"R$ 27,65","image":"https://img.example/1.jpg"},
                {"asin":"B1","name":"Sem preço","price":"","old_price":null,"image":null},
                {"asin":"","name":"Anúncio","price":"R$ 1,00","old_price":null,"image":null}]"#,
        )
        .unwrap();
        let [coffee] = &found[..] else {
            panic!("{} products", found.len())
        };
        assert_eq!(
            (coffee.sku.as_str(), coffee.price, coffee.list_price),
            ("B0182A2A0M", Some(Money(2189)), Some(Money(2765)))
        );
        assert_eq!(coffee.unit_price(), Some(Money(4378)));
        assert_eq!(coffee.url, "https://www.amazon.com.br/dp/B0182A2A0M");
    }
}
