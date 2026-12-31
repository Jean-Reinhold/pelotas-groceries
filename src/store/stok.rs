//! Stok Center in Pelotas. The shop runs on VIPCommerce.
//!
//! The service behind the pages answers with the token that the page gives to every visitor, or with the one of a customer.

use super::{CatalogSource, Progress, SingleSource};
use crate::{
    carts,
    error::{Error, Result},
    http::{Http, Request},
    money::Money,
    product::{Product, Step, StoreId, valid_ean},
    session::{Cookies, decode},
    size::{Content, Unit},
};
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;
use std::sync::LazyLock;

pub const HOST: &str = "https://www.stokonline.com.br";
pub const API: &str =
    "https://services.vipcommerce.com.br/api-admin/v1/org/130/filial/1/centro_distribuicao/1/loja";
const IMAGES: &str = "https://produto-assets-vipcommerce-com-br.br-se1.magaluobjects.com/250x250";
/// The delivery addresses of the customer. The cart needs only the ID of one.
pub const ADDRESSES: &str = "https://services.vipcommerce.com.br/api-admin/v1/org/130/filial/1/loja/clientes/enderecos/getEnderecosEntrega";

static TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"eyJ[\w-]+\.[\w-]+\.[\w-]+").expect("the pattern is valid"));

/// What the service wants to know about who asks.
pub struct Visit {
    bearer: String,
    id: String,
}

impl Visit {
    /// None when nobody is signed in.
    pub fn customer(cookies: &Cookies) -> Option<Visit> {
        Visit::with("cliente-token", cookies)
    }

    /// Uses the token of a visitor when there is one, because prices need no customer.
    fn visitor(cookies: &Cookies) -> Option<Visit> {
        Visit::with("vip-token", cookies).or_else(|| Visit::customer(cookies))
    }

    fn with(name: &str, cookies: &Cookies) -> Option<Visit> {
        let token = decode(cookies.get(name)?);
        Some(Visit {
            bearer: format!("Bearer {}", TOKEN.find(&token)?.as_str()),
            id: decode(cookies.get("sessao-id").map_or("", String::as_str)),
        })
    }

    /// Sends one request. CHANGE makes it a write.
    pub fn ask(&self, http: &impl Http, url: &str, change: Option<Value>) -> Result<Value> {
        carts::ask(
            http,
            &Request {
                method: if change.is_some() { "POST" } else { "GET" },
                url,
                headers: &[
                    ("authorization", &self.bearer),
                    ("sessao-id", &self.id),
                    ("domainkey", "stokonline.com.br"),
                    ("organizationid", "130"),
                ],
                json: change.map(|change| change.to_string()),
            },
        )
    }
}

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
    faixas_precos: Option<Vec<Range>>,
}

/// The price from a number of units on.
#[derive(Deserialize)]
struct Range {
    quantidade: u32,
    valor: String,
}

impl Item {
    /// Returns None when the store cannot sell the product now.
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
        let offer = (self.oferta.as_ref()).filter(|offer| matches!(offer.tipo_oferta_id, 1 | 7));
        let lower = offer
            .and_then(|offer| money(offer.preco_oferta.as_deref()))
            .filter(|price| *price < normal);
        let first = offer.and_then(|offer| offer.quantidade_minima).unwrap_or(1);
        // The store writes 10000 for no limit.
        let limit = offer
            .and_then(|offer| offer.quantidade_maxima)
            .filter(|limit| *limit < 10_000);
        let is_club = offer.is_some_and(|offer| offer.nome.to_lowercase().contains("clube"));
        let sale = lower.filter(|_| !is_club && first <= 1);
        let club = lower.filter(|_| is_club && first <= 1);
        let ranges = offer.and_then(|offer| offer.faixas_precos.as_deref());
        let steps = ranges
            .into_iter()
            .flatten()
            .filter_map(|range| Some((range.quantidade, money(Some(&range.valor))?)))
            .chain(lower.filter(|_| !is_club).map(|price| (first, price)))
            .filter(|(from, price)| *from > 1 && *price < sale.unwrap_or(normal))
            .map(|(from, price)| Step { from, price });
        let mut steps: Vec<Step> = steps.collect();
        steps.sort_by_key(|step| step.from);
        let url = format!("{HOST}/produto/{}/{}", self.produto_id, self.link);
        let base = Product::new(
            StoreId::StokCenter,
            self.produto_id.to_string(),
            self.descricao,
            url,
        );
        let stock = self
            .quantidade_maxima
            .and_then(|max| max.parse::<f64>().ok())
            .filter(|max| *max < 1000.0)
            .map(|max| max as u32);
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
            steps,
            content: weight
                .filter(|_| by_kilogram)
                .map(|weight| Content::new(weight, Unit::Kilogram))
                .or(base.content),
            // The cart refuses more units than the offer allows. It does not sell the rest at the normal price.
            max_quantity: stock.into_iter().chain(limit).min(),
            image: self.imagem.map(|image| format!("{IMAGES}/{image}")),
            ..base
        })
    }
}

pub struct Stok<H> {
    pub http: H,
    pub cookies: Cookies,
}

impl<H: Http> Stok<H> {
    fn read_json(&self, path: &str) -> Result<Value> {
        let visit = Visit::visitor(&self.cookies).ok_or_else(|| {
            Error::input(
                "Stok Center shows its prices after a sign-in. Run: groceries login stok-center",
            )
        })?;
        visit.ask(&self.http, &format!("{API}{path}"), None)
    }
}

impl<H: Http> CatalogSource for Stok<H> {
    fn catalog(&self, progress: Progress) -> Result<Vec<Product>> {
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

impl<H: Http> SingleSource for Stok<H> {
    fn read(&self, known: &Product) -> Result<Option<Product>> {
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
                p.max_quantity,
            )
        };
        assert_eq!(prices("null"), (1559, None, None, Some(385)));
        assert_eq!(
            prices(&offer("Clube", 1, 1, 10000)),
            (1459, None, Some(1299), Some(385))
        );
        // The offer allows fewer units than the store has.
        assert_eq!(
            prices(&offer("Clube Tradicional", 1, 1, 20)),
            (1459, None, Some(1299), Some(20))
        );
        assert_eq!(
            prices(&offer("Oferta", 1, 1, 10000)),
            (1299, Some(1459), None, Some(385))
        );
        assert_eq!(
            prices(&offer("Desconto 2 Un", 7, 1, 100)),
            (1299, Some(1459), None, Some(100))
        );
        // A lower price only from 3 units, or for a set of products.
        for other in [
            offer("Mais por menos", 1, 3, 10000),
            offer("CLIQUE P/ COMBO", 4, 1, 1),
        ] {
            assert_eq!(prices(&other), (1459, None, None, Some(385)), "{other}");
        }
    }

    #[test]
    fn reads_the_prices_for_several_units() {
        let steps = |offer: &str| -> Vec<(u32, i64)> {
            let steps = read(offer, "UN", 1.0).steps;
            steps.iter().map(|step| (step.from, step.price.0)).collect()
        };
        assert_eq!(steps("null"), []);
        assert_eq!(steps(&offer("Oferta", 1, 1, 10000)), []);
        assert_eq!(steps(&offer("Mais por menos", 1, 3, 10000)), [(3, 1299)]);
        // The store lists the ranges in any order. One that is not cheaper than a single unit is no offer.
        let ranges = r#""faixas_precos":[{"quantidade":4,"valor":"10.99"},{"quantidade":2,"valor":"11.99"},{"quantidade":6,"valor":"12.99"}]}"#;
        let several = offer("Desconto 2 Un", 7, 1, 100).replace('}', &format!(",{ranges}"));
        assert_eq!(steps(&several), [(2, 1199), (4, 1099)]);
        assert_eq!(steps(&offer("CLIQUE P/ COMBO", 4, 3, 1)), []);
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
