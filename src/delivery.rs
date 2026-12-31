//! Reads what each store charges to deliver to the user's area.
//!
//! The requests contain only the postal code or no address at all, and never the user's own cart.

use crate::{
    db::Db,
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

/// The rule of a store now, and the end of its first delivery window in the time of Pelotas: "2026-12-31T12:00".
/// Not every store shows a window.
pub type Quote = (Delivery, Option<String>);

/// What to ask the fee for: the products of the list at this store, or else any product that it sells.
pub fn goods(db: &Db, store: StoreId) -> Result<Vec<(String, u32)>> {
    let mut goods = BTreeMap::new();
    for mut line in db.lines()? {
        if let Some(choice) = line.choices.remove(&store)
            && let Some(product) = choice.product.filter(|product| product.price.is_some())
        {
            *goods.entry(product.sku).or_insert(0) += choice.packs;
        }
    }
    if goods.is_empty() {
        let products = db.catalog(store)?.into_iter();
        let plenty = products.max_by_key(|p| p.max_quantity.unwrap_or(u32::MAX));
        goods.extend(plenty.map(|product| (product.sku, 1)));
    }
    Ok(goods.into_iter().collect())
}

/// The rule that a store publishes. It applies until the tool knows the fee.
pub fn published(store: StoreId) -> Delivery {
    let minimum = match store {
        // "Compra Mínima de R$200,00" on the home page.
        StoreId::Treichel => Money(20000),
        // "Valor mínimo para compras com entrega: R$ 50,00" on the delivery page.
        StoreId::GuanabaraDomPedro | StoreId::GuanabaraDAlmeida | StoreId::GbMix => Money(5000),
        _ => Money::ZERO,
    };
    // The fast delivery of Stok Center costs this for up to 25 units. It shows other fees only after a sign-in.
    let fee = if store == StoreId::StokCenter {
        Money(1490)
    } else {
        Money::ZERO
    };
    Delivery {
        fee,
        minimum,
        ..Delivery::default()
    }
}

/// Asks Treichel for the fee to a postal code, and for the end of the first delivery window at that fee. The fee can depend on the products.
pub fn treichel(http: &impl Http, cep: &str, items: &[(String, u32)]) -> Result<Quote> {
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

/// Reads the fee of Peruzzo for the address of the account. `items` is the value of the order.
/// Without an order, takes the highest fee that an order can have.
pub fn peruzzo(answer: &Value, items: Option<Money>) -> Result<Delivery> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Service {
        min_order_price: Option<f64>,
        min_value_for_free_delivery: Option<f64>,
        standard_price: Option<f64>,
        #[serde(default)]
        delivery_values: Vec<Step>,
    }
    /// The fee for orders in a range of values.
    #[derive(Deserialize)]
    struct Step {
        from: f64,
        to: f64,
        price: f64,
    }
    let services: Vec<Service> = serde_json::from_value(answer["deliveries"].clone())
        .map_err(|e| Error::data(format!("cannot read the delivery fee of Peruzzo: {e}")))?;
    let money = |value: Option<f64>| Money::from_reais(value.unwrap_or(0.0));
    services
        .into_iter()
        .map(|service| {
            let minimum = money(service.min_order_price);
            let applies = |step: &&Step| match items {
                Some(items) => {
                    (Money::from_reais(step.from)..=Money::from_reais(step.to)).contains(&items)
                }
                None => Money::from_reais(step.to) >= minimum,
            };
            let steps = service
                .delivery_values
                .iter()
                .filter(applies)
                .map(|step| Money::from_reais(step.price));
            Delivery {
                fee: steps.max().unwrap_or(money(service.standard_price)),
                minimum,
                free_from: Some(money(service.min_value_for_free_delivery))
                    .filter(|free| *free > Money::ZERO),
                ..Delivery::default()
            }
        })
        .min_by_key(|delivery| delivery.fee)
        .ok_or_else(|| Error::data("Peruzzo does not deliver to the address of the account"))
}

/// Reads the fee of a branch on Osuper for the address of the account, and the end of the first free delivery window.
/// AREA is null when the branch does not deliver there. DAYS lists the windows of each day.
pub fn osuper(branch: StoreId, area: &Value, days: &Value) -> Result<Quote> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Area {
        price: f64,
        min_free_delivery_per_area: Option<Free>,
        /// A toll or a ferry costs extra.
        delivery_fee_per_area: Option<Extra>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Free {
        active: bool,
        min_order_value_free_delivery: Option<f64>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Extra {
        active: bool,
        delivery_fee: Option<f64>,
    }
    #[derive(Deserialize)]
    struct Day {
        date: String,
        schedules: Vec<Window>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Window {
        end_time: String,
        disabled: bool,
    }
    let unreadable = |e: serde_json::Error| {
        Error::data(format!("cannot read the delivery fee of {branch}: {e}"))
    };
    let area: Option<Area> = serde_json::from_value(area.clone()).map_err(unreadable)?;
    let area = area.ok_or_else(|| {
        Error::data(format!(
            "{branch} does not deliver to the address of the account"
        ))
    })?;
    let days: Vec<Day> = serde_json::from_value(days.clone()).map_err(unreadable)?;
    let extra = area
        .delivery_fee_per_area
        .filter(|extra| extra.active)
        .and_then(|extra| extra.delivery_fee);
    let free = area
        .min_free_delivery_per_area
        .filter(|free| free.active)
        .and_then(|free| free.min_order_value_free_delivery);
    let first = days
        .iter()
        .flat_map(|day| day.schedules.iter().map(move |window| (day, window)))
        .filter(|(_, window)| !window.disabled)
        .filter_map(|(day, window)| {
            Some(format!(
                "{}T{}",
                day.date.get(..10)?,
                window.end_time.get(..5)?
            ))
        })
        .min();
    Ok((
        Delivery {
            fee: Money::from_reais(area.price + extra.unwrap_or(0.0)),
            free_from: free.map(Money::from_reais),
            ..published(branch)
        },
        first,
    ))
}

/// Reads the fee of Stok Center for the address of the account, and the end of the first delivery window.
pub fn stok(services: &Value) -> Result<Quote> {
    #[derive(Deserialize)]
    struct Service {
        frete: f64,
        retirada_loja: bool,
        /// Only the staff of the store can choose these, for example to collect a return.
        exclusivo_televendas: bool,
        data_entrega: Option<String>,
    }
    let services: Vec<Service> = serde_json::from_value(services.clone())
        .map_err(|e| Error::data(format!("cannot read the delivery fee of Stok Center: {e}")))?;
    let service = services
        .into_iter()
        .filter(|service| !service.retirada_loja && !service.exclusivo_televendas)
        .min_by_key(|service| Money::from_reais(service.frete))
        .ok_or_else(|| Error::data("Stok Center does not deliver to the address of the account"))?;
    // "2026-12-31 15:00:00" becomes "2026-12-31T15:00".
    let first = service
        .data_entrega
        .and_then(|end| Some(end.get(..16)?.replace(' ', "T")));
    Ok((
        Delivery {
            fee: Money::from_reais(service.frete),
            ..published(StoreId::StokCenter)
        },
        first,
    ))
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
    use crate::{http::Response, product::Product};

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
        let (delivery, arrives) = treichel(&store, "96010300", &[("4442".into(), 1)]).unwrap();
        assert_eq!((delivery.fee, delivery.minimum), (Money(990), Money(20000)));
        assert_eq!(arrives.as_deref(), Some("2026-12-31T12:00"));
        assert!(
            treichel(
                &Store(r#"{"logisticsInfo":[{"slas":[]}]}"#),
                "01001000",
                &[("4442".into(), 1)]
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
            treichel(&store, "96010300", &[("1".into(), 1), ("2".into(), 1)])
                .unwrap()
                .0
                .fee,
            Money(990)
        );
    }

    #[test]
    fn asks_for_the_fee_of_the_products_on_the_list() {
        let store = StoreId::Nicolini;
        let db = Db::in_memory().unwrap();
        assert_eq!(goods(&db, store).unwrap(), []);
        let product = |sku: &str, price: Option<i64>, max| Product {
            price: price.map(Money),
            max_quantity: max,
            ..Product::new(store, sku, "P", "")
        };
        let (rare, common) = (product("1", Some(5), Some(2)), product("2", Some(5), None));
        db.save_catalog(store, &[rare, common]).unwrap();
        assert_eq!(goods(&db, store).unwrap(), [("2".into(), 1)]);
        for (sku, price) in [("7", Some(5)), ("7", Some(5)), ("8", None)] {
            let line = db.add_line("leite", 3).unwrap();
            db.choose(line, store, Some(&product(sku, price, None)), 3, None)
                .unwrap();
        }
        assert_eq!(goods(&db, store).unwrap(), [("7".into(), 6)]);
        assert_eq!(goods(&db, StoreId::Peruzzo).unwrap(), []);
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

    #[test]
    fn reads_the_fee_and_the_first_free_window_of_guanabara() {
        let area = |free: bool, extra: bool| {
            json!({"price": 9.9, "minFreeDeliveryPerArea": {"active": free, "minOrderValueFreeDelivery": 400},
                "deliveryFeePerArea": {"active": extra, "deliveryFee": 20}})
        };
        let days = json!([
            {"date": "2026-12-30", "schedules": [{"endTime": "20:00", "disabled": true}]},
            {"date": "2026-12-31", "schedules": [{"endTime": "13:00", "disabled": true}, {"endTime": "15:00", "disabled": false}]},
            {"date": "2027-01-02", "schedules": []}
        ]);
        let read = |area: &Value, days: &Value| osuper(StoreId::GuanabaraDAlmeida, area, days);
        let (rule, first) = read(&area(false, false), &days).unwrap();
        assert_eq!(
            (rule.fee, rule.minimum, rule.free_from, first.as_deref()),
            (Money(990), Money(5000), None, Some("2026-12-31T15:00"))
        );
        let (rule, first) = read(&area(true, true), &json!([])).unwrap();
        assert_eq!(
            (rule.fee, rule.free_from, first),
            (Money(2990), Some(Money(40000)), None)
        );
        assert!(read(&Value::Null, &days).is_err());
    }

    #[test]
    fn reads_the_delivery_of_stok_center_and_not_the_pickup() {
        let service = |fee: f64, pickup: bool, staff: bool, end: &str| json!({"frete": fee, "retirada_loja": pickup, "exclusivo_televendas": staff, "data_entrega": end});
        let pickup = service(0.0, true, false, "2026-12-31 12:00:00");
        let returns = service(0.0, false, true, "2027-01-02 12:00:00");
        let delivery = service(17.9, false, false, "2026-12-31 15:00:00");
        let (rule, first) = stok(&json!([pickup, delivery, returns])).unwrap();
        assert_eq!(
            (rule.fee, first.as_deref()),
            (Money(1790), Some("2026-12-31T15:00"))
        );
        assert!(stok(&json!([pickup, returns])).is_err());
    }

    #[test]
    fn reads_the_fee_of_peruzzo_for_the_value_of_an_order() {
        let answer = json!({"deliveries": [{"id": "1", "minOrderPrice": 100, "minValueForFreeDelivery": 0, "standardPrice": 0,
            "deliveryValues": [{"from": 0, "to": 99.99, "price": 25}, {"from": 100, "to": 199.99, "price": 15.5}, {"from": 200, "to": 999999.99, "price": 8}]}]});
        let fee = |items| peruzzo(&answer, items).unwrap().fee;
        // The step for small orders does not count, because the store refuses them.
        assert_eq!(fee(None), Money(1550));
        assert_eq!(
            (fee(Some(Money(10000))), fee(Some(Money(20000)))),
            (Money(1550), Money(800))
        );
        let rule = peruzzo(&answer, None).unwrap();
        assert_eq!((rule.minimum, rule.free_from), (Money(10000), None));

        let plain = json!({"deliveries": [{"minOrderPrice": null, "minValueForFreeDelivery": 300, "standardPrice": 12}]});
        let rule = peruzzo(&plain, None).unwrap();
        assert_eq!(
            (rule.fee, rule.free_from),
            (Money(1200), Some(Money(30000)))
        );
        assert!(peruzzo(&json!({"deliveries": []}), None).is_err());
    }
}
