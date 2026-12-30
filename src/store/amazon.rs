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

/// The merchant ID of Amazon.com.br itself. Other sellers send their products apart and set their own shipping
/// price, so an order with them has a cost that this tool cannot know.
const AMAZON: &str = "A1ZZFT5FULY4LN";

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

/// Reads who sells and who ships a product, from its own page.
const READ_OFFER: &str = r#"(() => {
    if (document.querySelector('form[action*="validateCaptcha"], #captchacharacters')) return 'check'
    if (document.readyState !== 'complete') return null
    const text = selector => document.querySelector(selector)?.innerText.replace(/\s+/g, ' ').trim() ?? ''
    return JSON.stringify({
        merchant: document.querySelector('#merchantID')?.value ?? '',
        shipper: text('#merchantInfoFeature_feature_div'),
        price: document.querySelector('#corePrice_feature_div .a-offscreen')?.textContent ?? '',
        name: text('#productTitle'),
    })
})()"#;

#[derive(Deserialize)]
struct Offer {
    merchant: String,
    shipper: String,
    price: String,
    name: String,
}

/// Gives the current price when Amazon itself sells and ships the product. Every doubt is an error.
fn check_offer(json: &str) -> Result<(String, Money)> {
    let offer: Offer = serde_json::from_str(json)
        .map_err(|e| Error::data(format!("cannot read the Amazon product: {e}")))?;
    let Some(price) = Money::parse(&offer.price).filter(|_| !offer.name.is_empty()) else {
        return Err(Error::input("Amazon does not sell this product now"));
    };
    let shipper = offer
        .shipper
        .replace("Enviado", "")
        .replace("Vendido", "")
        .replace(['/', ' '], "");
    if offer.merchant != AMAZON || shipper != "Amazon.com.br" {
        return Err(Error::input(
            "another seller sells or ships this product, so its shipping price is unknown",
        ));
    }
    Ok((offer.name, price))
}

fn human_check() -> Error {
    Error::input(
        "Amazon asks for a check that you are human. Answer it in the Chrome window, then try again",
    )
}

impl Amazon<'_> {
    /// Opens the page of a product and updates its name and price. Fails when Amazon is not the seller and the shipper.
    pub fn check(&mut self, product: &mut Product) -> Result<()> {
        self.browser.go(&product.url)?;
        match self.browser.wait_for(READ_OFFER, Duration::from_secs(20))? {
            Some(answer) if answer == "check" => Err(human_check()),
            Some(answer) => {
                let (name, price) = check_offer(answer.as_str().unwrap_or_default())?;
                let fresh = Product::new(
                    StoreId::Amazon,
                    product.sku.clone(),
                    name,
                    product.url.clone(),
                );
                (product.name, product.content, product.price) =
                    (fresh.name, fresh.content, Some(price));
                product.list_price = product.list_price.filter(|old| *old > price);
                Ok(())
            }
            None => Err(Error::Network {
                host: "Amazon".into(),
                reason: "the product page did not load in 20 seconds".into(),
            }),
        }
    }
}

impl LiveSource for Amazon<'_> {
    fn search(&mut self, query: &str) -> Result<Vec<Product>> {
        self.browser.go(&format!(
            "https://www.amazon.com.br/s?k={}&rh=p_6%3A{AMAZON}",
            url_part(query)
        ))?;
        match self.browser.wait_for(READ_PAGE, Duration::from_secs(20))? {
            Some(answer) if answer == "check" => Err(human_check()),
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

    #[test]
    fn refuses_other_sellers_and_shippers() {
        let offer = |merchant: &str, shipper: &str, price: &str| {
            check_offer(&serde_json::json!({"merchant": merchant, "shipper": shipper, "price": price, "name": "Café 500g"}).to_string())
        };
        assert_eq!(
            offer(AMAZON, "Enviado / Vendido Amazon.com.br", "R$21,89").unwrap(),
            ("Café 500g".into(), Money(2189))
        );
        for (merchant, shipper) in [
            ("A2OTHER", "Enviado / Vendido Loja do Zé"),
            ("A2OTHER", "Enviado Amazon.com.br Vendido Loja do Zé"),
            (AMAZON, "Enviado Loja do Zé Vendido Amazon.com.br"),
            (AMAZON, ""),
            ("", "Enviado / Vendido Amazon.com.br"),
        ] {
            assert!(
                offer(merchant, shipper, "R$21,89").is_err(),
                "{merchant} {shipper}"
            );
        }
        assert!(offer(AMAZON, "Enviado / Vendido Amazon.com.br", "").is_err());
    }
}
