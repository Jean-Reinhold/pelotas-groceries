//! The carts of the stores, through the same requests that their own pages send.
//!
//! These requests call only the cart. None of them opens a checkout step or sends an address.

use crate::{
    delivery::{self, Quote},
    error::{Error, Result},
    fill::{Cart, Held, HeldItems, Item},
    http::{Http, Request},
    money::Money,
    optimize::Delivery,
    product::StoreId,
    session::{Cookies, Sessions, header, renew},
    store::{Platform, osuper, stok},
};
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

/// The names of the stores in the file with the sign-ins.
pub const TREICHEL: &str = "treichel";
pub const NICOLINI: &str = "nicolini";
pub const PERUZZO: &str = "peruzzo";
pub const STOK: &str = "stok-center";

static TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("<[^>]*>").expect("the pattern is valid"));

fn no_sign_in(store: StoreId) -> Error {
    Error::input(format!(
        "nobody is signed in to {store}. Run: groceries login {}",
        store.slug()
    ))
}

/// Sends one request. The reason that a store gives for an error becomes a message for the user.
pub(crate) fn ask(http: &impl Http, request: &Request) -> Result<Value> {
    let response = http.send(request)?;
    let (host, status) = (request.host(), response.status);
    match status {
        200..=299 => response.json(),
        401 | 403 | 429 => Err(Error::Refused { host, status }),
        _ => {
            let data: Value = response.json().unwrap_or_default();
            let reason = data["message"]
                .as_str()
                .or(data["error"]["message"].as_str())
                .or(data["errors"][0]["message"].as_str())
                .or(data["error"].as_str());
            Err(match reason {
                Some(text) => Error::data(TAG.replace_all(text, "").replace("&quot;", "\"")),
                None => Error::Status { host, status },
            })
        }
    }
}

/// Reads the lines of a cart. A store can keep one product in two lines. LINE gives the SKU, the amount in thousandths
/// and the total.
fn held(lines: &Value, line: impl Fn(&Value) -> Option<(String, i64, Money)>) -> Result<HeldItems> {
    let mut cart = HeldItems::new();
    for item in lines.as_array().into_iter().flatten() {
        let (sku, amount, total) =
            line(item).ok_or_else(|| Error::data("cannot read a product in the cart"))?;
        let entry: &mut Held = cart.entry(sku).or_default();
        entry.amount += amount;
        entry.total += total;
    }
    Ok(cart)
}

/// Stores write IDs as a text or as a number.
fn id(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn thousandths(value: &Value) -> Option<i64> {
    Some((value.as_f64()? * 1000.0).round() as i64)
}

/// Treichel runs on VTEX. Its store has no conditional write. Adding names a SKU and keeps the larger quantity.
/// Lowering names a line number, so it reads the cart just before. `fill` then compares the whole cart.
pub struct TreichelCart<'a, H> {
    http: &'a H,
    id: String,
    has_customer: bool,
    cep: Option<String>,
}

const VTEX: &str = "https://delivery.atacadotreichel.com.br/api/checkout/pub/orderForm";
/// The cookie with the number of the cart: "__ofid=0123abcd".
const VTEX_CART: &str = "checkout.vtex.com";

fn vtex_id(cookies: &Cookies) -> Option<&str> {
    let id = cookies.get(VTEX_CART)?.rsplit('=').next()?;
    let valid = !id.is_empty() && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
    valid.then_some(id)
}

impl<'a, H: Http> TreichelCart<'a, H> {
    /// Opens the cart of the customer. Without a sign-in, starts a cart for a visitor and keeps its number.
    pub fn open(http: &'a H, sessions: &Sessions, cep: Option<String>) -> Result<Self> {
        let known = sessions.get(TREICHEL)?;
        let known = vtex_id(&known);
        let url = known.map_or(VTEX.to_string(), |id| format!("{VTEX}/{id}"));
        let form = ask(http, &Request::get(&url))?;
        let id = form["orderFormId"]
            .as_str()
            .ok_or_else(|| Error::data("Treichel did not give a cart"))?;
        // The store starts a new cart after an order.
        if known != Some(id) {
            sessions.save(
                TREICHEL,
                &Cookies::from([(VTEX_CART.into(), format!("__ofid={id}"))]),
            )?;
        }
        Ok(TreichelCart {
            http,
            id: id.to_string(),
            has_customer: !form["clientProfileData"].is_null(),
            cep,
        })
    }

    fn form(&self) -> Result<Value> {
        ask(self.http, &Request::get(&format!("{VTEX}/{}", self.id)))
    }
}

impl<H: Http> Cart for TreichelCart<'_, H> {
    fn read(&mut self) -> Result<HeldItems> {
        let mut form = self.form()?;
        if let Some(items) = form["items"].as_array_mut() {
            items.retain(|item| item["isGift"] != true);
        }
        held(&form["items"], |item| {
            let quantity = item["quantity"].as_i64()?;
            let total = item["priceDefinition"]["total"]
                .as_i64()
                .or_else(|| Some(item["sellingPrice"].as_i64()? * quantity))?;
            Some((id(&item["id"])?, quantity * 1000, Money(total)))
        })
    }

    fn change(&mut self, sku: &str, have: i64, want: i64) -> Result<()> {
        let quantity = want / 1000;
        let (action, change) = if have < want {
            (
                "items",
                json!({"id": sku, "quantity": quantity, "seller": "1"}),
            )
        } else {
            let form = self.form()?;
            let lines: Vec<usize> = form["items"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
                .filter(|(_, line)| line["id"] == sku && line["isGift"] != true)
                .map(|(index, _)| index)
                .collect();
            match lines[..] {
                [] => return Ok(()),
                [index] => (
                    "items/update",
                    json!({"index": index, "quantity": quantity}),
                ),
                _ => {
                    return Err(Error::data(
                        "the cart has this product twice. Correct it on the website",
                    ));
                }
            }
        };
        let url = format!("{VTEX}/{}/{action}", self.id);
        ask(
            self.http,
            &Request::post(&url, json!({"orderItems": [change]}).to_string()),
        )?;
        Ok(())
    }

    fn fee(&mut self, items: &[Item]) -> Result<Option<Money>> {
        let Some(cep) = &self.cep else {
            return Ok(None);
        };
        let items: Vec<(String, u32)> = items
            .iter()
            .map(|item| (item.product.sku.clone(), item.packs))
            .collect();
        Ok(Some(delivery::treichel(self.http, cep, &items)?.0.fee))
    }
}

/// Nicolini runs on WooCommerce. It has no account here. Whoever has the token has the cart, and the link hands it over.
pub struct NicoliniCart<'a, H> {
    http: &'a H,
    token: String,
    neighbourhood: Option<String>,
}

const WOO: &str = "https://pelotas.supernicolini.com.br/wp-json/wc/store/v1/cart";
const WOO_CART: &str = "cart-token";

impl<'a, H: Http> NicoliniCart<'a, H> {
    /// Opens the cart of the last fill. The store keeps it for two days, and then it starts a new one.
    pub fn open(http: &'a H, sessions: &Sessions, neighbourhood: Option<String>) -> Result<Self> {
        let known = sessions.get(NICOLINI)?;
        let known = known
            .get(WOO_CART)
            .map(|token| ("Cart-Token", token.as_str()));
        let answer = http.fetch(&Request {
            headers: known.as_slice(),
            ..Request::get(WOO)
        })?;
        let token = answer
            .header("Cart-Token")
            .ok_or_else(|| Error::data("Nicolini did not start a cart"))?;
        sessions.save(NICOLINI, &Cookies::from([(WOO_CART.into(), token.into())]))?;
        Ok(NicoliniCart {
            http,
            token: token.to_string(),
            neighbourhood,
        })
    }

    fn send(&self, action: &str, change: Option<Value>) -> Result<Value> {
        ask(
            self.http,
            &Request {
                method: if change.is_some() { "POST" } else { "GET" },
                url: &format!("{WOO}{action}"),
                headers: &[("Cart-Token", &self.token)],
                json: change.map(|change| change.to_string()),
            },
        )
    }
}

impl<H: Http> Cart for NicoliniCart<'_, H> {
    fn advice(&self) -> String {
        " Choose your neighbourhood there, because the store selects another one.".into()
    }

    fn read(&mut self) -> Result<HeldItems> {
        held(&self.send("", None)?["items"], |item| {
            let cents = |name: &str| item["totals"][name].as_str()?.parse::<i64>().ok();
            Some((
                id(&item["id"])?,
                thousandths(&item["quantity"])?,
                Money(cents("line_total")? + cents("line_total_tax").unwrap_or(0)),
            ))
        })
    }

    fn change(&mut self, sku: &str, _: i64, want: i64) -> Result<()> {
        let sku: u64 = sku
            .parse()
            .map_err(|_| Error::data("the Nicolini SKU is not a number"))?;
        let quantity = want / 1000;
        let cart = self.send("", None)?;
        let line = cart["items"]
            .as_array()
            .and_then(|items| items.iter().find(|line| line["id"] == sku));
        match line {
            // The store refuses an update to zero.
            Some(line) if quantity == 0 => {
                self.send("/remove-item", Some(json!({"key": line["key"]})))?
            }
            Some(line) => self.send(
                "/update-item",
                Some(json!({"key": line["key"], "quantity": quantity})),
            )?,
            None => self.send("/add-item", Some(json!({"id": sku, "quantity": quantity})))?,
        };
        Ok(())
    }

    fn fee(&mut self, _: &[Item]) -> Result<Option<Money>> {
        let Some(neighbourhood) = &self.neighbourhood else {
            return Ok(None);
        };
        delivery::nicolini_fee(&self.send("", None)?, neighbourhood).map(Some)
    }
}

/// Peruzzo keeps the cart with the account, so the user has to be signed in.
pub struct PeruzzoCart<'a, H> {
    http: &'a H,
    cookies: Cookies,
}

const MERCAFACIL: &str = "https://www.compreperuzzo.com.br/api/new-web";
/// The store accepts requests only for its own page.
const PERUZZO_ORIGIN: (&str, &str) = ("Origin", "https://www.compreperuzzo.com.br");

impl<'a, H: Http> PeruzzoCart<'a, H> {
    /// Checks the sign-in. The access token lasts a day, so this asks for a new one when the store does not take it.
    pub fn open(http: &'a H, sessions: &Sessions) -> Result<Self> {
        let cookies = sessions.get(PERUZZO)?;
        if cookies.is_empty() {
            return Err(no_sign_in(StoreId::Peruzzo));
        }
        let mut cart = PeruzzoCart { http, cookies };
        if cart.is_customer()? {
            return Ok(cart);
        }
        let _turn = sessions.renewal(PERUZZO)?;
        let cookies = sessions.get(PERUZZO)?;
        if cookies != cart.cookies {
            // Another command renewed it in the meantime.
            cart.cookies = cookies;
            if cart.is_customer()? {
                return Ok(cart);
            }
        }
        let answer = http.send(&Request {
            headers: &[PERUZZO_ORIGIN, ("Cookie", &header(&cart.cookies))],
            ..Request::post(&format!("{MERCAFACIL}/session/refresh"), "{}".into())
        })?;
        if (200..300).contains(&answer.status) {
            renew(&mut cart.cookies, &answer);
            // The old token can stop working now, so save the new one before anything else can fail.
            sessions.save(PERUZZO, &cart.cookies)?;
            if cart.is_customer()? {
                return Ok(cart);
            }
        }
        Err(no_sign_in(StoreId::Peruzzo))
    }

    fn is_customer(&self) -> Result<bool> {
        let query = "query Cart($storeId: ID!) { cart(storeId: $storeId) { quantityOfItems } }";
        match self.send(query, json!({})) {
            Ok(answer) => Ok(!answer["data"]["cart"].is_null()),
            Err(Error::Refused { status: 401, .. }) => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn send(&self, query: &str, mut variables: Value) -> Result<Value> {
        variables["storeId"] = json!("3");
        ask(
            self.http,
            &Request {
                headers: &[PERUZZO_ORIGIN, ("Cookie", &header(&self.cookies))],
                ..Request::post(
                    &format!("{MERCAFACIL}/graphql"),
                    json!({"query": query, "variables": variables}).to_string(),
                )
            },
        )
    }

    fn shop(&self, query: &str, variables: Value) -> Result<Value> {
        graphql(self.send(query, variables)?)
    }

    /// The delivery rule for the address of the account. None as `items` means any order.
    pub fn delivery(&self, items: Option<Money>) -> Result<Delivery> {
        let cart = self.shop(
            "query Cart($storeId: ID!) { cart(storeId: $storeId) { deliveryAddress { id } } }",
            json!({}),
        )?;
        let mut address = cart["cart"]["deliveryAddress"]["id"].clone();
        if address.is_null() {
            let me = self.shop("query Me { me { addresses { id main } } }", json!({}))?;
            address = main_address(&me["me"]["addresses"], "main")?;
        }
        let answer = self.shop(
            "query DeliverySimulation($storeId: ID!, $addressId: ID!) {
                deliverySimulation(storeId: $storeId, addressId: $addressId) { deliveries {
                    minOrderPrice minValueForFreeDelivery standardPrice deliveryValues { from to price } } } }",
            json!({"addressId": address}),
        )?;
        delivery::peruzzo(&answer["deliverySimulation"], items)
    }
}

/// Takes the data out of a GraphQL answer.
fn graphql(mut answer: Value) -> Result<Value> {
    match answer["errors"][0]["message"].as_str() {
        Some(error) => Err(Error::data(error)),
        None => Ok(answer["data"].take()),
    }
}

/// The ID of the main address, or of the first one.
fn main_address(addresses: &Value, main: &str) -> Result<Value> {
    let addresses = addresses.as_array().map_or(&[][..], Vec::as_slice);
    addresses
        .iter()
        .find(|address| address[main] == true || address[main] == 1)
        .or(addresses.first())
        .map(|address| address["id"].clone())
        .ok_or_else(|| Error::data("the account has no address. Add one on the website"))
}

impl<H: Http> Cart for PeruzzoCart<'_, H> {
    fn amount(&self, item: &Item) -> i64 {
        i64::from(item.packs) * item.weight()
    }

    fn read(&mut self) -> Result<HeldItems> {
        let answer = self.shop(
            "query Cart($storeId: ID!) { cart(storeId: $storeId) { cartItems { quantity price product { id } } } }",
            json!({}),
        )?;
        held(&answer["cart"]["cartItems"], |item| {
            let total = item["price"].as_f64()? * item["quantity"].as_f64()?;
            Some((
                id(&item["product"]["id"])?,
                thousandths(&item["quantity"])?,
                Money::from_reais(total),
            ))
        })
    }

    fn change(&mut self, sku: &str, _: i64, want: i64) -> Result<()> {
        let quantity = want as f64 / 1000.0;
        self.shop(
            "mutation AddOrUpdateCartItem($data: AddOrUpdateCartItemInput!) {
                addOrUpdateCartItem(data: $data) { cartItem { id } } }",
            json!({"data": {"productId": sku, "quantity": quantity, "storeId": "3"}}),
        )?;
        Ok(())
    }

    fn fee(&mut self, items: &[Item]) -> Result<Option<Money>> {
        let order: Money = items.iter().map(|item| item.total).sum();
        Ok(self.delivery(Some(order))?.cost(order))
    }
}

/// Stok Center keeps the cart with the account, so the user has to be signed in.
pub struct StokCart<'a, H> {
    http: &'a H,
    customer: stok::Visit,
    addresses: Value,
}

impl<'a, H: Http> StokCart<'a, H> {
    pub fn open(http: &'a H, sessions: &Sessions) -> Result<Self> {
        let customer = stok::Visit::customer(&sessions.get(STOK)?)
            .ok_or_else(|| no_sign_in(StoreId::StokCenter))?;
        // The store refuses this request from a visitor.
        match customer.ask(http, "GET", stok::ADDRESSES, None) {
            Ok(mut answer) => Ok(StokCart {
                http,
                customer,
                addresses: answer["data"].take(),
            }),
            Err(Error::Refused { status: 401, .. }) => Err(no_sign_in(StoreId::StokCenter)),
            Err(error) => Err(error),
        }
    }

    fn shop(&self, method: &'static str, path: &str, json: Option<Value>) -> Result<Value> {
        let url = format!("{}{path}", stok::API);
        Ok(self.customer.ask(self.http, method, &url, json)?["data"].take())
    }

    /// The fee and the first delivery window for the address of the account, for an order of this many units.
    pub fn delivery(&self, units: u32) -> Result<Quote> {
        let address = id(&main_address(&self.addresses, "principal")?)
            .ok_or_else(|| Error::data("cannot read the address of the account"))?;
        delivery::stok(&self.shop(
            "GET",
            &format!("/compras/checkout/calcular_frete/endereco/{address}/total_itens/{units}?peso_itens=0&tipo_cliente=1"),
            None,
        )?)
    }
}

impl<H: Http> Cart for StokCart<'_, H> {
    fn read(&mut self) -> Result<HeldItems> {
        held(&self.shop("GET", "/carrinhos", None)?["itens"], |item| {
            // A set of products has no product ID of its own.
            let sku = if item["tipo"] == 1 {
                id(&item["produto_id"])?
            } else {
                format!("set {}", id(&item["item_id"])?)
            };
            let number = |name: &str| {
                item[name]
                    .as_f64()
                    .or_else(|| item[name].as_str()?.parse().ok())
            };
            let (quantity, price) = (number("quantidade")?, number("preco")?);
            Some((
                sku,
                (quantity * 1000.0).round() as i64,
                Money::from_reais(price * quantity),
            ))
        })
    }

    fn change(&mut self, sku: &str, _: i64, want: i64) -> Result<()> {
        let product: u64 = sku
            .parse()
            .map_err(|_| Error::data("the Stok Center SKU is not a number"))?;
        if want > 0 {
            self.shop(
                "POST",
                "/carrinhos/atualizar_item/omnichannel",
                Some(json!({"mercadoria_id": product, "quantidade": want / 1000, "tipo": 1})),
            )?;
            return Ok(());
        }
        // Only the number of the line in the cart removes a product.
        let cart = self.shop("GET", "/carrinhos", None)?;
        let lines = cart["itens"].as_array().into_iter().flatten();
        for line in lines.filter(|line| line["tipo"] == 1 && line["produto_id"] == product) {
            let line = id(&line["item_id"])
                .ok_or_else(|| Error::data("cannot read a product in the cart"))?;
            self.shop("DELETE", &format!("/carrinhos/remover_item/{line}"), None)?;
        }
        Ok(())
    }

    fn fee(&mut self, items: &[Item]) -> Result<Option<Money>> {
        let units = items.iter().map(|item| item.packs).sum();
        Ok(Some(self.delivery(units)?.0.fee))
    }
}

/// A shop on Osuper keeps one cart per branch with the account, so the user has to be signed in.
pub struct OsuperCart<'a, H> {
    http: &'a H,
    token: String,
    shop: &'static osuper::Shop,
}

/// The cookies with the access token and the token that renews it.
const ACCESS: &str = "at";
const REFRESH: &str = "rt";

impl<'a, H: Http> OsuperCart<'a, H> {
    /// Checks the sign-in. The access token lasts 30 days, so this asks for a new one when the store does not take it.
    pub fn open(http: &'a H, sessions: &Sessions, shop: &'static osuper::Shop) -> Result<Self> {
        let mut cookies = sessions.get(shop.account)?;
        let token = |cookies: &Cookies, name: &str| {
            crate::session::decode(cookies.get(name).map_or("", String::as_str))
        };
        let mut cart = OsuperCart {
            http,
            token: token(&cookies, ACCESS),
            shop,
        };
        if !cart.token.is_empty() && cart.is_customer()? {
            return Ok(cart);
        }
        let _turn = sessions.renewal(shop.account)?;
        let now = sessions.get(shop.account)?;
        if now != cookies {
            // The other branch renewed it in the meantime.
            cookies = now;
            cart.token = token(&cookies, ACCESS);
            if cart.is_customer()? {
                return Ok(cart);
            }
        }
        let refresh = token(&cookies, REFRESH);
        if refresh.is_empty() {
            return Err(no_sign_in(shop.store));
        }
        let answer = osuper::ask(
            http,
            shop,
            None,
            "mutation RefreshSessionMutation($refreshToken: String!) {
                refreshSession(refreshToken: $refreshToken) { token refreshToken } }",
            json!({"refreshToken": refresh}),
        )?;
        let new = &answer["data"]["refreshSession"];
        let Some(access) = new["token"].as_str() else {
            return Err(no_sign_in(shop.store));
        };
        cart.token = access.to_string();
        cookies.insert(ACCESS.into(), access.into());
        if let Some(refresh) = new["refreshToken"].as_str() {
            cookies.insert(REFRESH.into(), refresh.into());
        }
        sessions.save(shop.account, &cookies)?;
        if cart.is_customer()? {
            Ok(cart)
        } else {
            Err(no_sign_in(shop.store))
        }
    }

    fn is_customer(&self) -> Result<bool> {
        let query = "query Customer { customerViewer { id } }";
        match osuper::ask(self.http, self.shop, Some(&self.token), query, json!({})) {
            // The store answers an old token with an error in the data.
            Ok(answer) => Ok(!answer["data"]["customerViewer"].is_null()),
            Err(Error::Refused { status: 401, .. }) => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn shop(&self, query: &str, mut variables: Value) -> Result<Value> {
        variables["storeId"] = json!(self.shop.id);
        graphql(osuper::ask(
            self.http,
            self.shop,
            Some(&self.token),
            query,
            variables,
        )?)
    }

    /// The fee and the first free window for the address of the account.
    pub fn delivery(&self) -> Result<Quote> {
        let answer = self.shop(
            "query Area($storeId: ID!) { customerViewer { id defaultAddress { id
                deliveryArea(storeId: $storeId) { id price minFreeDeliveryPerArea { active minOrderValueFreeDelivery }
                    deliveryFeePerArea { active deliveryFee } } } } }",
            json!({}),
        )?;
        let address = &answer["customerViewer"]["defaultAddress"];
        if address.is_null() {
            return Err(Error::data(
                "the account has no address. Add one on the website",
            ));
        }
        let windows = self.shop(
            "query Windows($storeId: ID!, $addressId: ID, $deliveryType: DeliveryType!) {
                publicViewer(storeId: $storeId) { id schedules(storeId: $storeId, addressId: $addressId, deliveryType: $deliveryType) {
                    date schedules { endTime disabled } } } }",
            json!({"addressId": address["id"], "deliveryType": "DELIVERY"}),
        )?;
        let days = match &windows["publicViewer"]["schedules"] {
            Value::Null => &json!([]),
            days => days,
        };
        delivery::osuper(self.shop.store, &address["deliveryArea"], days)
    }
}

impl<H: Http> Cart for OsuperCart<'_, H> {
    fn amount(&self, item: &Item) -> i64 {
        i64::from(item.packs) * item.weight()
    }

    fn advice(&self) -> String {
        format!(
            " On the website, choose the branch {} to see it.",
            self.shop.branch
        )
    }

    fn read(&mut self) -> Result<HeldItems> {
        let answer = self.shop(
            "query Cart($storeId: ID!) { customerViewer { id
                customerCart(storeId: $storeId) { id items { id quantity total product { id } } } } }",
            json!({}),
        )?;
        held(&answer["customerViewer"]["customerCart"]["items"], |item| {
            Some((
                id(&item["product"]["id"])?,
                thousandths(&item["quantity"])?,
                Money::from_reais(item["total"].as_f64()?),
            ))
        })
    }

    fn change(&mut self, sku: &str, _: i64, want: i64) -> Result<()> {
        self.shop(
            "mutation UpdateCartItem($storeId: ID!, $productId: ID!, $quantity: Float!) {
                updateCartItem(storeId: $storeId, productId: $productId, quantity: $quantity) { id } }",
            json!({"productId": sku, "quantity": want as f64 / 1000.0}),
        )?;
        Ok(())
    }

    fn fee(&mut self, items: &[Item]) -> Result<Option<Money>> {
        let order: Money = items.iter().map(|item| item.total).sum();
        Ok(self.delivery()?.0.cost(order))
    }
}

/// Where the user lives. Treichel and Nicolini calculate their fee with it, and the other stores with the address of
/// the account.
#[derive(Clone, Debug, Default)]
pub struct Area {
    pub cep: Option<String>,
    pub neighbourhood: Option<String>,
}

/// Opens the cart of the user at a store.
pub fn open<'a>(
    http: &'a impl Http,
    sessions: &Sessions,
    store: StoreId,
    area: Area,
) -> Result<Box<dyn Cart + 'a>> {
    Ok(match store.platform() {
        Platform::Vtex => Box::new(TreichelCart::open(http, sessions, area.cep)?),
        Platform::Osuper(shop) => Box::new(OsuperCart::open(http, sessions, shop)?),
        Platform::WooCommerce => Box::new(NicoliniCart::open(http, sessions, area.neighbourhood)?),
        Platform::Mercafacil => Box::new(PeruzzoCart::open(http, sessions)?),
        Platform::VipCommerce => Box::new(StokCart::open(http, sessions)?),
    })
}

/// Asks a store what it charges now to deliver these goods to the user. An input error says what the store still needs.
pub fn quote(
    http: &impl Http,
    sessions: &Sessions,
    store: StoreId,
    area: Area,
    goods: &[(String, u32)],
) -> Result<Quote> {
    let any = || {
        let missing = || {
            Error::input(format!(
                "no catalogue yet. Run: groceries sync {}",
                store.slug()
            ))
        };
        goods.first().map(|(sku, _)| sku).ok_or_else(missing)
    };
    match store.platform() {
        Platform::Vtex => {
            let missing = "it needs your postal code. Run: groceries address --cep CEP";
            let cep = area.cep.ok_or_else(|| Error::input(missing))?;
            any()?;
            delivery::treichel(http, &cep, goods)
        }
        Platform::WooCommerce => {
            let missing =
                "it needs your neighbourhood. Run: groceries address --neighbourhood NAME";
            let name = area.neighbourhood.ok_or_else(|| Error::input(missing))?;
            Ok((delivery::nicolini(http, &name, any()?)?, None))
        }
        Platform::Mercafacil => Ok((PeruzzoCart::open(http, sessions)?.delivery(None)?, None)),
        Platform::VipCommerce => {
            let units = goods.iter().map(|(_, packs)| packs).sum::<u32>().max(1);
            StokCart::open(http, sessions)?.delivery(units)
        }
        Platform::Osuper(shop) => OsuperCart::open(http, sessions, shop)?.delivery(),
    }
}

/// Whether the store takes the saved sign-in. Nicolini needs none.
pub fn is_signed_in(http: &impl Http, sessions: &Sessions, store: StoreId) -> Result<bool> {
    let opened = match store.platform() {
        Platform::Vtex => {
            if vtex_id(&sessions.get(TREICHEL)?).is_none() {
                return Ok(false);
            }
            return Ok(TreichelCart::open(http, sessions, None)?.has_customer);
        }
        Platform::WooCommerce => Ok(()),
        Platform::Mercafacil => PeruzzoCart::open(http, sessions).map(drop),
        Platform::VipCommerce => StokCart::open(http, sessions).map(drop),
        Platform::Osuper(shop) => OsuperCart::open(http, sessions, shop).map(drop),
    };
    match opened {
        Ok(()) => Ok(true),
        Err(Error::Input(_)) => Ok(false),
        Err(error) => Err(error),
    }
}

/// The page with the filled cart, for the browser of the user. Whoever has the link of Treichel or Nicolini has the
/// cart, so only the local page uses it, and no message shows it.
pub fn link(sessions: &Sessions, store: StoreId) -> Result<String> {
    let missing = || Error::input(format!("{store} has no cart yet"));
    Ok(match store.platform() {
        Platform::Vtex => {
            let cookies = sessions.get(TREICHEL)?;
            let id = vtex_id(&cookies).ok_or_else(missing)?;
            format!("https://delivery.atacadotreichel.com.br/checkout/?orderFormId={id}#/cart")
        }
        Platform::WooCommerce => {
            let cookies = sessions.get(NICOLINI)?;
            let token = cookies.get(WOO_CART).ok_or_else(missing)?;
            format!("https://pelotas.supernicolini.com.br/carrinho/?session={token}")
        }
        Platform::Mercafacil => "https://www.compreperuzzo.com.br/pelotas/checkout/carrinho".into(),
        Platform::VipCommerce => format!("{}/carrinho", stok::HOST),
        Platform::Osuper(shop) => format!("{}/", shop.host),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        http::Response,
        product::Product,
        session::tests::{Temporary, cookies},
        size::{Content, Unit},
    };
    use std::sync::Mutex;

    /// Gives the answers in this order, and keeps what the tool sent.
    struct Store {
        answers: Mutex<Vec<Response>>,
        sent: Mutex<Vec<(String, String, String)>>,
    }

    fn store(answers: &[(u16, &str)]) -> Store {
        let answers = answers.iter().rev().map(|(status, body)| Response {
            status: *status,
            headers: vec![],
            body: body.to_string(),
        });
        Store {
            answers: Mutex::new(answers.collect()),
            sent: Mutex::default(),
        }
    }

    impl Http for Store {
        fn send(&self, request: &Request) -> Result<Response> {
            let headers: Vec<String> = request
                .headers
                .iter()
                .map(|(name, value)| format!("{name}: {value}"))
                .collect();
            self.sent.lock().unwrap().push((
                format!("{} {}", request.method, request.url),
                headers.join("\n"),
                request.json.clone().unwrap_or_default(),
            ));
            Ok(self.answers.lock().unwrap().pop().expect("one more answer"))
        }
    }

    fn item(sku: &str, packs: u32) -> Item {
        Item {
            product: Product::new(StoreId::Treichel, sku, "P", ""),
            packs,
            total: Money(500),
            lines: vec![],
        }
    }

    #[test]
    fn treichel_adds_by_sku_and_lowers_by_line() {
        let sessions = Temporary::create();
        let form = r#"{"orderFormId":"ab12","clientProfileData":null,"items":[
            {"id":"9","quantity":1,"sellingPrice":100},
            {"id":"7","quantity":3,"sellingPrice":200,"priceDefinition":{"total":599}},
            {"id":"7","quantity":1,"sellingPrice":0,"isGift":true}]}"#;
        let http = store(&[
            (200, form),
            (200, form),
            (200, "{}"),
            (200, form),
            (200, "{}"),
        ]);
        let mut cart = TreichelCart::open(&http, &sessions.0, None).unwrap();
        let read = cart.read().unwrap();
        assert_eq!((read["7"].amount, read["7"].total), (3000, Money(599)));
        assert_eq!(read["9"].total, Money(100));
        cart.change("8", 0, 2000).unwrap();
        cart.change("7", 3000, 2000).unwrap();
        let sent = http.sent.lock().unwrap();
        assert_eq!(
            (sent[2].0.as_str(), sent[2].2.as_str()),
            (
                "POST https://delivery.atacadotreichel.com.br/api/checkout/pub/orderForm/ab12/items",
                r#"{"orderItems":[{"id":"8","quantity":2,"seller":"1"}]}"#
            )
        );
        assert!(sent[4].0.ends_with("/ab12/items/update"));
        assert_eq!(sent[4].2, r#"{"orderItems":[{"index":1,"quantity":2}]}"#);
        // The next command goes on with the same cart, and the link opens it.
        assert!(
            link(&sessions.0, StoreId::Treichel)
                .unwrap()
                .contains("orderFormId=ab12#")
        );
    }

    #[test]
    fn peruzzo_renews_an_old_sign_in_once_and_saves_it() {
        let sessions = Temporary::create();
        sessions
            .0
            .save(
                PERUZZO,
                &cookies(&[("token", "old"), ("refreshToken", "r")]),
            )
            .unwrap();
        let visitor = r#"{"data":{"cart":null},"errors":[{"message":"missing token"}]}"#;
        let http = store(&[
            (200, visitor),
            (200, "{}"),
            (200, r#"{"data":{"cart":{}}}"#),
        ]);
        http.answers.lock().unwrap()[1].headers =
            vec![("set-cookie".into(), "token=new; Path=/".into())];
        PeruzzoCart::open(&http, &sessions.0).unwrap();
        assert_eq!(sessions.0.get(PERUZZO).unwrap()["token"], "new");
        assert!(http.sent.lock().unwrap()[2].1.contains("token=new"));

        // The store does not renew it, so the user has to sign in again.
        let http = store(&[(200, visitor), (401, "")]);
        let error = PeruzzoCart::open(&http, &sessions.0).err().unwrap();
        assert!(matches!(&error, Error::Input(text) if text.contains("groceries login peruzzo")));
    }

    #[test]
    fn guanabara_sends_the_weight_and_renews_the_token() {
        let sessions = Temporary::create();
        sessions
            .0
            .save("guanabara", &cookies(&[("at", "old"), ("rt", "r%3D")]))
            .unwrap();
        let http = store(&[
            (
                200,
                r#"{"data":null,"errors":[{"message":"Authentication required"}]}"#,
            ),
            (
                200,
                r#"{"data":{"refreshSession":{"token":"new","refreshToken":"r2"}}}"#,
            ),
            (200, r#"{"data":{"customerViewer":{"id":"1"}}}"#),
            (200, r#"{"data":{"updateCartItem":{"id":"1"}}}"#),
            (
                200,
                r#"{"data":null,"errors":[{"message":"Produto indisponível"}]}"#,
            ),
        ]);
        let mut cart = OsuperCart::open(&http, &sessions.0, &osuper::D_ALMEIDA).unwrap();
        let mut banana = item("5", 8);
        banana.product.by_weight = true;
        banana.product.content = Some(Content::new(0.1, Unit::Kilogram));
        assert_eq!(cart.amount(&banana), 800);
        cart.change("5", 0, 800).unwrap();
        let error = cart.change("5", 0, 800).unwrap_err().to_string();
        assert_eq!(error, "Produto indisponível");
        let sent = http.sent.lock().unwrap();
        assert!(sent[1].2.contains(r#""refreshToken":"r=""#));
        assert!(sent[3].1.contains("Bearer new"));
        assert!(sent[3].2.contains(r#""quantity":0.8,"storeId":"1392""#));
        let saved = sessions.0.get("guanabara").unwrap();
        assert_eq!((saved["at"].as_str(), saved["rt"].as_str()), ("new", "r2"));
    }

    #[test]
    fn stok_reads_sets_and_products() {
        let sessions = Temporary::create();
        let http = store(&[]);
        assert!(matches!(
            StokCart::open(&http, &sessions.0),
            Err(Error::Input(_))
        ));
        sessions
            .0
            .save(
                STOK,
                &cookies(&[("cliente-token", "%22eyJa.b.c%22"), ("sessao-id", "s%2F1")]),
            )
            .unwrap();
        let http = store(&[
            (200, r#"{"data":[{"id":4},{"id":5,"principal":true}]}"#),
            (
                200,
                r#"{"data":{"itens":[{"tipo":1,"produto_id":7,"quantidade":6,"preco":0.89},
                    {"tipo":2,"item_id":3,"quantidade":1,"preco":"9.35"}]}}"#,
            ),
            (
                200,
                r#"{"data":[{"frete":17.9,"retirada_loja":false,"exclusivo_televendas":false,"data_entrega":"2026-12-31 15:00:00"}]}"#,
            ),
            (
                400,
                r#"{"success":false,"error":"Quantidade <b>máxima</b>"}"#,
            ),
        ]);
        let mut cart = StokCart::open(&http, &sessions.0).unwrap();
        let read = cart.read().unwrap();
        assert_eq!((read["7"].amount, read["7"].total), (6000, Money(534)));
        assert_eq!(read["set 3"].total, Money(935));
        assert_eq!(cart.fee(&[item("7", 6)]).unwrap(), Some(Money(1790)));
        assert_eq!(
            cart.change("7", 6000, 99_000).unwrap_err().to_string(),
            "Quantidade máxima"
        );
        let sent = http.sent.lock().unwrap();
        assert!(sent[0].1.contains("authorization: Bearer eyJa.b.c"));
        assert!(sent[0].1.contains("sessao-id: s/1"));
        assert!(sent[2].0.contains("/endereco/5/total_itens/6?"));
    }

    #[test]
    fn a_product_leaves_every_cart_the_way_its_store_wants() {
        let sessions = Temporary::create();
        let form = r#"{"orderFormId":"ab12","items":[{"id":"7","quantity":3}]}"#;
        let http = store(&[(200, form), (200, form), (200, "{}")]);
        let mut cart = TreichelCart::open(&http, &sessions.0, None).unwrap();
        cart.change("7", 3000, 0).unwrap();
        let sent = http.sent.lock().unwrap().pop().unwrap();
        assert_eq!(sent.2, r#"{"orderItems":[{"index":0,"quantity":0}]}"#);

        let http = store(&[
            (200, "{}"),
            (200, r#"{"items":[{"id":7,"key":"k"}]}"#),
            (200, "{}"),
        ]);
        http.answers.lock().unwrap()[2].headers = vec![("Cart-Token".into(), "t".into())];
        let mut cart = NicoliniCart::open(&http, &sessions.0, None).unwrap();
        cart.change("7", 3000, 0).unwrap();
        let sent = http.sent.lock().unwrap().pop().unwrap();
        assert!(sent.0.ends_with("/cart/remove-item"));
        assert_eq!(sent.2, r#"{"key":"k"}"#);

        sessions
            .0
            .save(STOK, &cookies(&[("cliente-token", "eyJa.b.c")]))
            .unwrap();
        // The set of products has the number 7 too, and it stays.
        let items =
            r#"{"data":{"itens":[{"tipo":2,"item_id":7},{"tipo":1,"item_id":31,"produto_id":7}]}}"#;
        let http = store(&[(200, r#"{"data":[]}"#), (200, items), (200, "{}")]);
        let mut cart = StokCart::open(&http, &sessions.0).unwrap();
        cart.change("7", 3000, 0).unwrap();
        let sent = http.sent.lock().unwrap();
        assert_eq!(sent.len(), 3);
        assert!(sent[2].0.starts_with("DELETE ") && sent[2].0.ends_with("/remover_item/31"));
    }

    #[test]
    fn nicolini_goes_on_with_the_cart_of_the_last_fill() {
        let sessions = Temporary::create();
        let http = store(&[
            (200, "{}"),
            (200, r#"{"items":[]}"#),
            (201, "{}"),
            (
                200,
                r#"{"items":[{"id":7,"key":"k","quantity":2,"totals":{"line_total":"438","line_total_tax":"0"}}]}"#,
            ),
        ]);
        http.answers.lock().unwrap()[3].headers = vec![("Cart-Token".into(), "t1".into())];
        let mut cart = NicoliniCart::open(&http, &sessions.0, None).unwrap();
        cart.change("7", 0, 2000).unwrap();
        assert_eq!(cart.read().unwrap()["7"].total, Money(438));
        let sent = http.sent.lock().unwrap();
        assert_eq!(sent[0].1, "");
        assert!(sent[2].0.ends_with("/cart/add-item"));
        assert_eq!(sent[2].1, "Cart-Token: t1");
        let link = || link(&sessions.0, StoreId::Nicolini).unwrap();
        assert!(link().ends_with("?session=t1"));

        // The store gives a new token for the same cart each time.
        let http = store(&[(200, "{}")]);
        http.answers.lock().unwrap()[0].headers = vec![("Cart-Token".into(), "t2".into())];
        NicoliniCart::open(&http, &sessions.0, None).unwrap();
        assert_eq!(http.sent.lock().unwrap()[0].1, "Cart-Token: t1");
        assert!(link().ends_with("?session=t2"));
    }
}
