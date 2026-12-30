//! Supermercado Nicolini in Pelotas. The shop runs on WooCommerce.
//!
//! The product search of its API fails with HTTP 500, so the catalogue comes from the shop pages.

use super::{CatalogSource, Progress, SingleSource};
use crate::{
    error::{Error, Result},
    http::Http,
    money::Money,
    product::{Product, StoreId, valid_ean},
};
use scraper::{ElementRef, Html, Selector};
use std::sync::LazyLock;

const HOST: &str = "https://pelotas.supernicolini.com.br";
/// More broken pages than this mean that the whole shop has a problem.
const BROKEN_PAGES: u32 = 5;

pub struct Nicolini<H> {
    pub http: H,
}

struct Page {
    products: Vec<Product>,
    last_page: u32,
}

macro_rules! selector {
    ($name:ident, $css:literal) => {
        static $name: LazyLock<Selector> =
            LazyLock::new(|| Selector::parse($css).expect("the selector is valid"));
    };
}
selector!(CARD, "div.product-small.col");
selector!(LINK, "a.woocommerce-LoopProduct-link");
selector!(CATEGORY, "p.category");
selector!(PRICE, ".price > .amount, .price > ins .amount");
selector!(OLD_PRICE, ".price > del .amount");
selector!(CLUB_PRICE, "[style*='precoclube'] > div");
selector!(IMAGE, ".box-image img");
selector!(PAGE_NUMBER, "a.page-number");
selector!(QUANTITY, "input[name='quantity']");
selector!(MAIN, "div.product[id^='product-']");
selector!(MAIN_PRICE, "p.product-page-price");

fn text(element: ElementRef) -> String {
    element
        .text()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The text "Limite: 4" below a club price.
fn club_limit(prices: ElementRef) -> Option<u32> {
    let text = text(prices);
    let (_, rest) = text.split_once("Limite:")?;
    rest.split_whitespace()
        .next()?
        .parse()
        .ok()
        .filter(|limit| *limit > 0)
}

fn parse_page(html: &str) -> Page {
    let html = Html::parse_document(html);
    Page {
        products: html.select(&CARD).filter_map(parse_card).collect(),
        last_page: html
            .select(&PAGE_NUMBER)
            .filter_map(|link| text(link).replace('.', "").parse().ok())
            .max()
            .unwrap_or(1),
    }
}

/// Returns None for a product that is out of stock or has no price.
fn parse_card(card: ElementRef) -> Option<Product> {
    let first = |selector| card.select(selector).next();
    let money = |selector| first(selector).and_then(|e| Money::parse(&text(e)));
    if !card.value().classes().any(|class| class == "instock") {
        return None;
    }
    let id = card
        .value()
        .classes()
        .find_map(|class| class.strip_prefix("post-"))?;
    let link = first(&LINK)?;
    let url = link.attr("href")?;
    let price = money(&PRICE).filter(|price| *price > Money::ZERO)?;
    let club = money(&CLUB_PRICE).filter(|club| *club > Money::ZERO && *club < price);
    Some(Product {
        category: first(&CATEGORY).map(text).filter(|c| !c.is_empty()),
        // The address of a product ends with its barcode.
        ean: url
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .and_then(valid_ean),
        price: Some(price),
        list_price: money(&OLD_PRICE),
        club_price: club,
        club_limit: club.and_then(|_| club_limit(card)),
        max_quantity: first(&QUANTITY)
            .and_then(|input| input.attr("max"))
            .and_then(|max| max.parse().ok()),
        image: first(&IMAGE)
            .and_then(|image| image.attr("src"))
            .map(str::to_string),
        ..Product::new(StoreId::Nicolini, id, text(link), url)
    })
}

/// Reads the prices from the page of one product. The page also has cards of related products.
fn parse_product(html: &str, known: &Product) -> Result<Option<Product>> {
    let html = Html::parse_document(html);
    let id = format!("product-{}", known.sku);
    let main = html.select(&MAIN).find(|e| e.attr("id") == Some(&id));
    let main = main.ok_or_else(|| Error::data("the page of the product shows another product"))?;
    if !main.value().classes().any(|class| class == "instock") {
        return Ok(None);
    }
    let prices = main.select(&MAIN_PRICE).next();
    let Some(prices) = prices
        .and_then(|price| price.parent())
        .and_then(ElementRef::wrap)
    else {
        return Ok(None);
    };
    let money = |selector| {
        prices
            .select(selector)
            .next()
            .and_then(|e| Money::parse(&text(e)))
    };
    let Some(price) = money(&PRICE).filter(|price| *price > Money::ZERO) else {
        return Ok(None);
    };
    let club = money(&CLUB_PRICE).filter(|club| *club > Money::ZERO && *club < price);
    Ok(Some(Product {
        price: Some(price),
        list_price: money(&OLD_PRICE),
        club_price: club,
        club_limit: club.and_then(|_| club_limit(prices)),
        max_quantity: main
            .select(&QUANTITY)
            .next()
            .and_then(|input| input.attr("max"))
            .and_then(|max| max.parse().ok()),
        ..known.clone()
    }))
}

impl<H: Http> SingleSource for Nicolini<H> {
    fn read(&mut self, known: &Product) -> Result<Option<Product>> {
        match self.http.read(&known.url) {
            Ok(page) => parse_product(&page.body, known),
            Err(Error::Status { status: 404, .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

impl<H: Http> CatalogSource for Nicolini<H> {
    fn catalog(&self, progress: Progress) -> Result<Vec<Product>> {
        let mut products = Vec::new();
        let (mut page, mut last_page) = (1, 1);
        let mut broken = 0;
        while page <= last_page {
            let html = match self
                .http
                .read(&format!("{HOST}/loja/page/{page}/?orderby=date"))
            {
                Ok(response) => response.body,
                // One product can break its whole page on the server. The other pages still work.
                Err(Error::Status { status: 500, .. }) if page > 1 && broken < BROKEN_PAGES => {
                    broken += 1;
                    progress(&format!(
                        "page {page} is broken at the store. Up to 24 products are missing"
                    ));
                    page += 1;
                    continue;
                }
                Err(error) => return Err(error),
            };
            let mut found = parse_page(&html);
            if page == 1 && found.products.is_empty() {
                return Err(Error::data(
                    "the Nicolini shop page has no products that this tool can read",
                ));
            }
            products.append(&mut found.products);
            last_page = last_page.max(found.last_page);
            if page % 25 == 0 {
                progress(&format!("page {page} of {last_page}"));
            }
            page += 1;
        }
        Ok(products)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{Request, Response};

    const SHOP: &str = r#"
    <div class="product-small col has-hover product type-product post-1001964 status-publish first instock sale">
      <div class="box-image"><a href="https://pelotas.supernicolini.com.br/produto/7891991307321/"><img src="https://img.example/1.jpg"></a></div>
      <div class="title-wrapper"><p class="category uppercase"> CERVEJAS </p>
        <p class="name"><a href="https://pelotas.supernicolini.com.br/produto/7891991307321/" class="woocommerce-LoopProduct-link woocommerce-loop-product__link">CERVEJA ANTARCTICA ORIGINAL 473ML</a></p></div>
      <div class="price-wrapper"><span class="price"><del aria-hidden="true"><span class="woocommerce-Price-amount amount"><bdi><span>&#82;&#36;</span>&nbsp;69,90</bdi></span></del>
        <span class="screen-reader-text">O preço original era: R$&nbsp;69,90.</span><ins aria-hidden="true"><span class="woocommerce-Price-amount amount"><bdi><span>&#82;&#36;</span>&nbsp;59,99</bdi></span></ins></span>
        <div class="hide-for-medium" style="background-image:url(/precoclube5.png?&TIME=75); height:40px;"><div style="margin-left: 80px;"> R$ 57,48 </div></div><div class="hide-for-medium"> Limite: 48 </div>
        <div class="show-for-small" style="background-image:url(/precoclube6.png); height:40px;"><h6></h6><div> R$ 57,48 </div></div></div>
    </div>
    <div class="product-small col product type-product post-2538 instock">
      <input type="number" class="input-text qty text" name="quantity" value="1" min="0" max="4" step="1">
      <p class="name"><a href="https://pelotas.supernicolini.com.br/produto/banana-kg/" class="woocommerce-LoopProduct-link">BANANA PRATA &amp; CIA KG</a></p>
      <span class="price"><span class="woocommerce-Price-amount amount"><bdi><span>R$</span>&nbsp;1.031,49</bdi></span></span>
    </div>
    <div class="product-small col product type-product post-7 outofstock">
      <a href="https://pelotas.supernicolini.com.br/produto/7/" class="woocommerce-LoopProduct-link">SEM ESTOQUE</a>
      <span class="price"><span class="amount">R$ 1,00</span></span>
    </div>
    <a class="page-number" href="/loja/page/2/">2</a><a class="page-number" href="/loja/page/381/">381</a><a class="next page-number" href="/loja/page/2/"></a>"#;

    #[test]
    fn reads_the_shop_page() {
        let page = parse_page(SHOP);
        assert_eq!(page.last_page, 381);
        let [beer, banana] = &page.products[..] else {
            panic!("{} products", page.products.len())
        };
        assert_eq!(
            (beer.sku.as_str(), beer.name.as_str()),
            ("1001964", "CERVEJA ANTARCTICA ORIGINAL 473ML")
        );
        assert_eq!(
            (beer.price, beer.list_price, beer.club_price),
            (Some(Money(5999)), Some(Money(6990)), Some(Money(5748)))
        );
        assert_eq!(
            (beer.ean.as_deref(), beer.category.as_deref()),
            (Some("7891991307321"), Some("CERVEJAS"))
        );
        assert_eq!(beer.image.as_deref(), Some("https://img.example/1.jpg"));
        assert_eq!(
            (banana.name.as_str(), banana.price),
            ("BANANA PRATA & CIA KG", Some(Money(103149)))
        );
        assert_eq!(
            (banana.ean.as_deref(), banana.club_price, banana.list_price),
            (None, None, None)
        );
        assert_eq!((beer.max_quantity, banana.max_quantity), (None, Some(4)));
        assert_eq!((beer.club_limit, banana.club_limit), (Some(48), None));
    }

    #[test]
    fn reads_every_page_of_the_shop() {
        struct Shop;
        impl Http for Shop {
            fn send(&self, request: &Request) -> Result<Response> {
                let page: u32 = request.url.split('/').nth(5).unwrap().parse().unwrap();
                let body = SHOP
                    .replace("post-2538", &format!("post-{page}"))
                    .replace("381", "3");
                Ok(Response {
                    status: 200,
                    headers: vec![],
                    body,
                })
            }
        }
        let products = Nicolini { http: Shop }.catalog(&|_| ()).unwrap();
        assert_eq!(
            products.iter().map(|p| p.sku.as_str()).collect::<Vec<_>>(),
            ["1001964", "1", "1001964", "2", "1001964", "3"]
        );
    }

    #[test]
    fn skips_a_broken_page_but_not_a_broken_shop() {
        struct Broken(u32);
        impl Http for Broken {
            fn send(&self, request: &Request) -> Result<Response> {
                let page: u32 = request.url.split('/').nth(5).unwrap().parse().unwrap();
                let status = if (2..2 + self.0).contains(&page) {
                    500
                } else {
                    200
                };
                Ok(Response {
                    status,
                    headers: vec![],
                    body: SHOP.replace("381", "9"),
                })
            }
            fn retry_pause(&self) -> std::time::Duration {
                std::time::Duration::ZERO
            }
        }
        assert_eq!(
            Nicolini { http: Broken(1) }.catalog(&|_| ()).unwrap().len(),
            8 * 2
        );
        assert!(Nicolini { http: Broken(6) }.catalog(&|_| ()).is_err());
    }

    #[test]
    fn reads_the_price_of_the_product_and_not_of_a_related_one() {
        let page = |class: &str, club: &str| {
            format!(
                r#"<div id="product-sidebar"></div><div id="product-5" class="product type-product {class}">
                <div class="price-wrapper"><p class="price product-page-price"><del><span class="amount">R$ 69,90</span></del>
                <ins><span class="amount">R$ 59,99</span></ins></p>{club}</div>
                <input name="quantity" max="8"><div class="related">{SHOP}</div></div>"#
            )
        };
        let known = Product::new(StoreId::Nicolini, "5", "CERVEJA", "");
        let club = r#"<div style="background-image:url(/precoclube5.png)"><div>R$ 57,00</div></div><div>Limite: 4</div>"#;
        let read = parse_product(&page("instock", club), &known)
            .unwrap()
            .unwrap();
        assert_eq!(
            (read.price, read.list_price),
            (Some(Money(5999)), Some(Money(6990)))
        );
        assert_eq!(
            (read.club_price, read.club_limit, read.max_quantity),
            (Some(Money(5700)), Some(4), Some(8))
        );
        assert_eq!(
            parse_product(&page("instock", ""), &known)
                .unwrap()
                .unwrap()
                .club_price,
            None
        );
        assert_eq!(
            parse_product(&page("outofstock", ""), &known).unwrap(),
            None
        );
        assert!(parse_product("<p>Another page</p>", &known).is_err());
    }
}
