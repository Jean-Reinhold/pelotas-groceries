//! Stok Center in Pelotas. The shop runs on VIPCommerce.
//!
//! The shop refuses programs that are not a browser, so the requests run in its own page. They use the token that
//! the page gives to every visitor. The token stays in the page.

use super::{CatalogSource, Progress, SingleSource};
use crate::{
    browser::Browser,
    error::{Error, Result},
    money::Money,
    product::{Product, StoreId, valid_ean},
    size::{Content, Unit},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{thread, time::Duration};

pub const HOST: &str = "https://www.stokonline.com.br";
pub const API: &str =
    "https://services.vipcommerce.com.br/api-admin/v1/org/130/filial/1/centro_distribuicao/1/loja";
const IMAGES: &str = "https://produto-assets-vipcommerce-com-br.br-se1.magaluobjects.com/250x250";
/// The delivery addresses of the customer. The cart needs only the ID of one.
pub const ADDRESSES: &str = "https://services.vipcommerce.com.br/api-admin/v1/org/130/filial/1/loja/clientes/enderecos/getEnderecosEntrega";
/// JavaScript that gives the headers of a request. TOKEN is `vip-token` for a visitor or `cliente-token` for a customer.
pub const HEADERS: &str = r"const headers = token => ({
    authorization: 'Bearer ' + (document.cookie.match(RegExp(token + '=[^;]*?(eyJ[\\w-]+\\.[\\w-]+\\.[\\w-]+)'))?.[1] ?? ''),
    'sessao-id': decodeURIComponent(document.cookie.match(/sessao-id=([^;]*)/)?.[1] ?? ''),
    domainkey: 'stokonline.com.br', organizationid: '130', 'content-type': 'application/json'})";
/// JavaScript that gives true only when a customer is signed in. The store refuses this request from a visitor.
pub const SIGNED_IN: &str = r"location.host === 'www.stokonline.com.br' && /cliente-token=/.test(document.cookie) &&
    fetch('https://services.vipcommerce.com.br/api-admin/v1/org/130/filial/1/loja/clientes/enderecos/getEnderecosEntrega', {headers: {
        authorization: 'Bearer ' + (document.cookie.match(/cliente-token=[^;]*?(eyJ[\w-]+\.[\w-]+\.[\w-]+)/)?.[1] ?? ''),
        'sessao-id': decodeURIComponent(document.cookie.match(/sessao-id=([^;]*)/)?.[1] ?? ''),
        domainkey: 'stokonline.com.br', organizationid: '130'}}).then(answer => answer.ok)";
const PAUSE: Duration = Duration::from_millis(750);

#[derive(Deserialize)]
struct Item {
    produto_id: u64,
    descricao: String,
    imagem: Option<String>,
    disponivel: bool,
    preco: String,
    quantidade_maxima: Option<String>,
    link: String,
    codigo_barras: Option<String>,
    oferta: Option<Offer>,
    unidade_sigla: Option<String>,
    /// What one unit in the cart weighs, for goods with a price per kilogram.
    quantidade_unidade_diferente: Option<f64>,
}

#[derive(Deserialize)]
struct Offer {
    nome: String,
    /// 1 is a lower price, 7 has steps, 4 is a set of products.
    tipo_oferta_id: u32,
    preco_antigo: Option<String>,
    preco_oferta: Option<String>,
    quantidade_minima: Option<u32>,
    quantidade_maxima: Option<u32>,
}

impl Item {
    /// Returns None when the store cannot sell the product now. Offers that need several units do not count.
    fn product(self, category: Option<&str>) -> Option<Product> {
        let money = |text: Option<&str>| {
            let price = text?.parse::<f64>().ok().filter(|price| *price > 0.0)?;
            Some(Money::from_reais(price))
        };
        if !self.disponivel {
            return None;
        }
        // The page shows this price for one unit when there is an offer. It can differ from `preco`.
        let old = self
            .oferta
            .as_ref()
            .and_then(|offer| money(offer.preco_antigo.as_deref()));
        let normal = old.or(money(Some(&self.preco)))?;
        let offer = self.oferta.as_ref().filter(|offer| {
            matches!(offer.tipo_oferta_id, 1 | 7)
                && offer.quantidade_minima.is_none_or(|min| min <= 1)
        });
        let lower = offer
            .and_then(|offer| money(offer.preco_oferta.as_deref()))
            .filter(|price| *price < normal);
        // The store writes 10000 for no limit.
        let limit = offer
            .and_then(|offer| offer.quantidade_maxima)
            .filter(|limit| *limit < 10_000);
        let is_club = offer.is_some_and(|offer| offer.nome.to_lowercase().contains("clube"));
        // A lower price with a small limit is not the price of a large order, so it stays out.
        let sale = lower.filter(|_| !is_club && limit.is_none_or(|limit| limit >= 100));
        let club = lower.filter(|_| is_club);
        let url = format!("{HOST}/produto/{}/{}", self.produto_id, self.link);
        let base = Product::new(
            StoreId::StokCenter,
            self.produto_id.to_string(),
            self.descricao,
            url,
        );
        let weight = self
            .quantidade_unidade_diferente
            .filter(|weight| *weight > 0.0);
        let by_kilogram = self.unidade_sigla.as_deref() == Some("KG");
        Some(Product {
            category: category.map(str::to_string),
            ean: self.codigo_barras.as_deref().and_then(valid_ean),
            price: Some(sale.unwrap_or(normal)),
            list_price: sale.map(|_| normal),
            club_price: club,
            club_limit: limit.filter(|_| club.is_some()),
            content: weight
                .filter(|_| by_kilogram)
                .map(|weight| Content::new(weight, Unit::Kilogram))
                .or(base.content),
            max_quantity: self
                .quantidade_maxima
                .and_then(|max| max.parse::<f64>().ok())
                .filter(|max| *max < 1000.0)
                .map(|max| max as u32),
            image: self.imagem.map(|image| format!("{IMAGES}/{image}")),
            ..base
        })
    }
}

pub struct Stok<'a> {
    browser: &'a mut Browser,
}

impl<'a> Stok<'a> {
    pub fn open(browser: &'a mut Browser) -> Result<Self> {
        browser.go(HOST)?;
        // The page asks for the token of a visitor while it loads.
        match browser.wait_for(
            "/vip-token=/.test(document.cookie) && /sessao-id=/.test(document.cookie)",
            Duration::from_secs(25),
        )? {
            Some(_) => Ok(Stok { browser }),
            None => Err(Error::data("the page of Stok Center did not load")),
        }
    }

    fn read_json(&mut self, path: &str) -> Result<Value> {
        let mut answer = self.browser.run(&format!(
            "(async () => {{
                {HEADERS}
                const answer = await fetch({}, {{headers: headers('vip-token')}})
                return {{status: answer.status, body: answer.ok ? await answer.json() : null}}
            }})()",
            json!(format!("{API}{path}"))
        ))?;
        let host = "Stok Center".to_string();
        match answer["status"].as_u64().unwrap_or(0) as u16 {
            200 => Ok(answer["body"].take()),
            status @ (401 | 403 | 429) => Err(Error::Refused { host, status }),
            status => Err(Error::Status { host, status }),
        }
    }

    fn catalog(&mut self, progress: Progress) -> Result<Vec<Product>> {
        #[derive(Deserialize)]
        struct Department {
            #[serde(rename = "classificacao_mercadologica_id")]
            id: u32,
            descricao: String,
        }
        let answer = self.read_json("/classificacoes_mercadologicas/departamentos/arvore")?;
        let departments: Vec<Department> = parse(answer["data"].clone())?;
        let mut products = Vec::new();
        for department in departments {
            let (mut page, mut last_page) = (1, 1);
            while page <= last_page {
                thread::sleep(PAUSE);
                let mut answer = self.read_json(&format!(
                    "/classificacoes_mercadologicas/departamentos/{}/produtos?page={page}&limit=100",
                    department.id
                ))?;
                last_page = answer["paginator"]["total_pages"].as_u64().unwrap_or(1);
                let items: Vec<Item> = parse(answer["data"].take())?;
                products.extend(
                    items
                        .into_iter()
                        .filter_map(|item| item.product(Some(&department.descricao))),
                );
                page += 1;
            }
            progress(&department.descricao);
        }
        Ok(products)
    }
}

fn parse<T: serde::de::DeserializeOwned>(value: Value) -> Result<T> {
    serde_json::from_value(value)
        .map_err(|e| Error::data(format!("cannot read the products of Stok Center: {e}")))
}

/// Opens its own tab for the download.
pub struct StokCatalog {
    pub open: fn() -> Result<Browser>,
}

impl CatalogSource for StokCatalog {
    fn catalog(&self, progress: Progress) -> Result<Vec<Product>> {
        Stok::open(&mut (self.open)()?)?.catalog(progress)
    }
}

impl SingleSource for Stok<'_> {
    fn read(&mut self, known: &Product) -> Result<Option<Product>> {
        thread::sleep(PAUSE);
        let mut answer = match self.read_json(&format!("/produtos/{}/detalhes", known.sku)) {
            Ok(answer) => answer,
            Err(Error::Status { status: 404, .. }) => return Ok(None),
            Err(error) => return Err(error),
        };
        let item: Item = parse(answer["data"]["produto"].take())?;
        Ok(item.product(known.category.as_deref()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(offer: &str, unit: &str, weight: f64) -> Product {
        let item: Item = serde_json::from_str(&format!(
            r#"{{"produto_id":11196,"descricao":"Maionese Heinz 400g","imagem":"6bc.jpg","disponivel":true,"preco":"15.59",
            "quantidade_maxima":"385","link":"maionese-heinz-400g","codigo_barras":"7896102582949","oferta":{offer},
            "unidade_sigla":"{unit}","quantidade_unidade_diferente":{weight}}}"#
        ))
        .unwrap();
        item.product(Some("Mercearia Alimentos")).unwrap()
    }

    fn offer(name: &str, kind: u32, min: u32, max: u32) -> String {
        format!(
            r#"{{"nome":"{name}","tipo_oferta_id":{kind},"preco_antigo":"14.59","preco_oferta":"12.99","quantidade_minima":{min},"quantidade_maxima":{max}}}"#
        )
    }

    #[test]
    fn reads_the_price_of_one_unit() {
        let prices = |offer: &str| {
            let p = read(offer, "UN", 1.0);
            (
                p.price.unwrap().0,
                p.list_price.map(|p| p.0),
                p.club_price.map(|p| p.0),
                p.club_limit,
            )
        };
        assert_eq!(prices("null"), (1559, None, None, None));
        assert_eq!(
            prices(&offer("Clube", 1, 1, 10000)),
            (1459, None, Some(1299), None)
        );
        assert_eq!(
            prices(&offer("Clube Tradicional", 1, 1, 20)),
            (1459, None, Some(1299), Some(20))
        );
        assert_eq!(
            prices(&offer("Oferta", 1, 1, 10000)),
            (1299, Some(1459), None, None)
        );
        assert_eq!(
            prices(&offer("Desconto 2 Un", 7, 1, 100)),
            (1299, Some(1459), None, None)
        );
        // From 3 units, as a set of products, or for a few units only.
        for other in [
            offer("Mais por menos", 1, 3, 10000),
            offer("CLIQUE P/ COMBO", 4, 1, 1),
            offer("Oferta", 1, 1, 2),
        ] {
            assert_eq!(prices(&other), (1459, None, None, None), "{other}");
        }
    }

    #[test]
    fn reads_the_product_and_its_weight() {
        let mayo = read("null", "UN", 1.0);
        assert_eq!(
            (mayo.sku.as_str(), mayo.ean.as_deref(), mayo.max_quantity),
            ("11196", Some("7896102582949"), Some(385))
        );
        assert_eq!(
            mayo.url,
            "https://www.stokonline.com.br/produto/11196/maionese-heinz-400g"
        );
        assert_eq!(mayo.content, Some(Content::new(0.4, Unit::Kilogram)));
        // The price of tomatoes is for the pack of 0.8 kg, and not for a kilogram.
        let tomatoes = read("null", "KG", 0.8);
        assert_eq!(
            (tomatoes.content, tomatoes.by_weight),
            (Some(Content::new(0.8, Unit::Kilogram)), false)
        );
        assert_eq!(tomatoes.total(false, 2), Some(Money(3118)));
    }
}
