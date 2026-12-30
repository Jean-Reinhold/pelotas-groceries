//! Reads what each store charges to deliver to the user's area.
//!
//! The requests contain only the postal code or no address at all, and never the user's own cart.

use crate::{
    error::{Error, Result},
    http::{Http, Request},
    money::Money,
    optimize::Delivery,
    product::StoreId,
    text::fold,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The rule that a store publishes. It applies until the tool knows the fee.
pub fn published(store: StoreId) -> Delivery {
    let minimum = match store {
        // "Compra Mínima de R$200,00" on the home page.
        StoreId::Treichel => Money(20000),
        // "Valor mínimo para compras com entrega: R$ 50,00" on the delivery page.
        StoreId::GuanabaraDomPedro | StoreId::GuanabaraDAlmeida => Money(5000),
        _ => Money::ZERO,
    };
    Delivery {
        minimum,
        ..Delivery::default()
    }
}

/// Asks Treichel for the fee to a postal code, and for the end of the first delivery window at that fee. The fee can depend on the products.
pub fn treichel(
    http: &impl Http,
    cep: &str,
    items: &[(&str, u32)],
) -> Result<(Delivery, Option<String>)> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Answer {
        logistics_info: Vec<Logistics>,
    }
    #[derive(Deserialize)]
    struct Logistics {
        slas: Vec<Sla>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Sla {
        id: String,
        price: i64,
        delivery_channel: String,
        #[serde(default)]
        available_delivery_windows: Vec<Window>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Window {
        /// The store sends its local time here, although the name says UTC.
        end_date_utc: String,
        #[serde(default)]
        price: i64,
    }
    let items: Vec<Value> = items
        .iter()
        .map(|(sku, quantity)| json!({"id": sku, "quantity": quantity, "seller": "1"}))
        .collect();
    let body = json!({"items": items, "country": "BRA", "postalCode": cep});
    let url = "https://delivery.atacadotreichel.com.br/api/checkout/pub/orderForms/simulation";
    let answer: Answer = http.fetch(&Request::post(url, body.to_string()))?.json()?;
    // The store splits the fee over the products. Only a service that delivers every product counts.
    let products = answer.logistics_info.len();
    let mut services: BTreeMap<String, (usize, i64, Vec<Window>)> = BTreeMap::new();
    for sla in answer
        .logistics_info
        .into_iter()
        .flat_map(|logistics| logistics.slas)
    {
        if sla.delivery_channel == "delivery" {
            let service = services
                .entry(sla.id)
                .or_insert_with(|| (0, 0, sla.available_delivery_windows));
            service.0 += 1;
            service.1 += sla.price;
        }
    }
    let offers: Vec<(i64, Option<String>)> = services
        .into_values()
        .filter(|(count, ..)| *count == products)
        .flat_map(|(_, price, windows)| {
            // A window can cost extra. Without windows, only the fee is known.
            let mut offers: Vec<_> = windows
                .into_iter()
                .map(|w| (price + w.price, w.end_date_utc.get(..16).map(String::from)))
                .collect();
            if offers.is_empty() {
                offers.push((price, None));
            }
            offers
        })
        .collect();
    let fee = offers.iter().map(|(fee, _)| *fee).min();
    let fee = fee.ok_or_else(|| Error::data(format!("Treichel does not deliver to {cep}")))?;
    let first = offers
        .into_iter()
        .filter(|(price, _)| *price == fee)
        .filter_map(|(_, end)| end)
        .min();
    Ok((
        Delivery {
            fee: Money(fee),
            ..published(StoreId::Treichel)
        },
        first,
    ))
}

/// Asks Nicolini for the fees of all neighbourhoods and picks one. Uses a new cart without a user.
pub fn nicolini(http: &impl Http, neighbourhood: &str, sku: &str) -> Result<Delivery> {
    const API: &str = "https://pelotas.supernicolini.com.br/wp-json/wc/store/v1/cart";
    let cart = http.fetch(&Request::get(API))?;
    let token = cart
        .header("Cart-Token")
        .ok_or_else(|| Error::data("Nicolini did not start a cart"))?;
    let id: u64 = sku
        .parse()
        .map_err(|_| Error::data("the Nicolini SKU is not a number"))?;
    let url = format!("{API}/add-item");
    let request = Request {
        headers: &[("Cart-Token", token)],
        ..Request::post(&url, json!({"id": id, "quantity": 1}).to_string())
    };
    let answer: Value = http.fetch(&request)?.json()?;
    let fee = nicolini_fee(&answer, neighbourhood)?;
    Ok(Delivery {
        fee,
        ..published(StoreId::Nicolini)
    })
}

/// The fee for a neighbourhood in a cart of Nicolini.
pub fn nicolini_fee(cart: &Value, neighbourhood: &str) -> Result<Money> {
    let rates = cart["shipping_rates"][0]["shipping_rates"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let areas: Vec<(String, i64)> = rates
        .iter()
        .filter(|rate| rate["method_id"] == "flat_rate")
        .filter_map(|rate| {
            Some((
                area(rate["name"].as_str()?),
                rate["price"].as_str()?.parse().ok()?,
            ))
        })
        .collect();
    let wanted = area(neighbourhood);
    match areas.iter().find(|(name, _)| *name == wanted) {
        Some((_, fee)) => Ok(Money(*fee)),
        None => {
            let names: Vec<&str> = areas.iter().map(|(name, _)| name.as_str()).collect();
            Err(Error::input(format!(
                "Nicolini has no delivery area '{neighbourhood}'. Its areas: {}",
                names.join(", ")
            )))
        }
    }
}

/// "Bairro PORTO. Valor entrega" gives "porto".
fn area(name: &str) -> String {
    let name = name
        .split(". Valor")
        .next()
        .unwrap_or(name)
        .replace("&#8211;", " ");
    let name = fold(&name).split_whitespace().collect::<Vec<_>>().join(" ");
    name.strip_prefix("bairro ").unwrap_or(&name).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::Response;

    struct Store(&'static str);
    impl Http for Store {
        fn send(&self, request: &Request) -> Result<Response> {
            if request.url.ends_with("add-item") {
                assert_eq!(request.headers, [("Cart-Token", "anonymous")]);
            }
            Ok(Response {
                status: 200,
                headers: vec![("cart-token".into(), "anonymous".into())],
                body: self.0.into(),
            })
        }
    }

    #[test]
    fn reads_the_cheapest_delivery_of_treichel() {
        let store = Store(
            r#"{"logisticsInfo":[{"slas":[{"id":"store","price":0,"deliveryChannel":"pickup-in-point"},
            {"id":"late","price":990,"deliveryChannel":"delivery","availableDeliveryWindows":[
                {"endDateUtc":"2026-12-30T20:00:59+00:00","price":500},{"endDateUtc":"2026-12-31T18:00:59+00:00","price":0}]},
            {"id":"early","price":990,"deliveryChannel":"delivery","availableDeliveryWindows":[{"endDateUtc":"2026-12-31T12:00:59+00:00","price":0}]}]}]}"#,
        );
        let (delivery, arrives) = treichel(&store, "96010300", &[("4442", 1)]).unwrap();
        assert_eq!((delivery.fee, delivery.minimum), (Money(990), Money(20000)));
        assert_eq!(arrives.as_deref(), Some("2026-12-31T12:00"));
        assert!(
            treichel(
                &Store(r#"{"logisticsInfo":[{"slas":[]}]}"#),
                "01001000",
                &[("4442", 1)]
            )
            .is_err()
        );
    }

    #[test]
    fn adds_up_the_fee_that_treichel_splits_over_the_products() {
        let sla = |id: &str, price: i64| {
            format!(r#"{{"id":"{id}","price":{price},"deliveryChannel":"delivery"}}"#)
        };
        let answer = format!(
            r#"{{"logisticsInfo":[{{"slas":[{},{}]}},{{"slas":[{}]}}]}}"#,
            sla("morning", 700),
            sla("only-first-product", 1),
            sla("morning", 290)
        );
        let store = Store(Box::leak(answer.into_boxed_str()));
        assert_eq!(
            treichel(&store, "96010300", &[("1", 1), ("2", 1)])
                .unwrap()
                .0
                .fee,
            Money(990)
        );
    }

    #[test]
    fn picks_the_neighbourhood_at_nicolini() {
        let store = Store(
            r#"{"shipping_rates":[{"shipping_rates":[
            {"name":"BALSA . Valor entrega","price":"1099","method_id":"flat_rate"},
            {"name":"Bairro PORTO. Valor entrega","price":"1199","method_id":"flat_rate"},
            {"name":"TRÊS VENDAS . Valor entrega","price":"999","method_id":"flat_rate"},
            {"name":"Retirar no Supermercado","price":"0","method_id":"local_pickup"}]}]}"#,
        );
        let fee = |name: &str| nicolini(&store, name, "2538").map(|d| d.fee.0).ok();
        assert_eq!(
            [
                fee("Balsa"),
                fee("porto"),
                fee("Tres Vendas"),
                fee("Bairro Porto")
            ],
            [Some(1099), Some(1199), Some(999), Some(1199)]
        );
        let error = nicolini(&store, "Copacabana", "2538")
            .unwrap_err()
            .to_string();
        assert!(error.contains("balsa, porto, tres vendas"), "{error}");
    }
}
