//! The carts of the stores in the Chrome window of this tool.
//!
//! These scripts call only the cart. No script here opens a checkout step or sends an address.

use crate::{
    browser::Browser,
    delivery,
    error::{Error, Result},
    fill::{Cart, Held, HeldItems, Item},
    http::Http,
    money::Money,
    optimize::Delivery,
    product::StoreId,
    store::{
        guanabara::{choose_branch, shop_id},
        stok,
    },
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(20);

#[derive(Deserialize)]
struct Row {
    sku: String,
    amount: i64,
    total: Money,
}

/// Adds up the lines of a cart. A store can keep one product in two lines.
fn held(rows: Vec<Row>) -> HeldItems {
    let mut cart = HeldItems::new();
    for row in rows {
        let entry: &mut Held = cart.entry(row.sku).or_default();
        entry.amount += row.amount;
        entry.total += row.total;
    }
    cart
}

/// Runs the body of an async function in the page. An error of the store becomes a message for the user.
fn ask<T: DeserializeOwned>(browser: &mut Browser, body: &str) -> Result<T> {
    let mut answer = browser.run(&format!(
        "(async () => {{
            const json = async (url, options) => {{
                const answer = await fetch(url, options), data = await answer.json()
                if (!answer.ok) throw Error(String(data.message ?? data.error?.message ?? 'HTTP ' + answer.status).replace(/<[^>]*>/g, ''))
                return data
            }}
            try {{ return {{ok: await (async () => {{ {body} }})()}} }} catch (error) {{ return {{error: String(error.message)}} }}
        }})()"
    ))?;
    if let Some(error) = answer["error"].as_str() {
        return Err(Error::data(error));
    }
    serde_json::from_value(answer["ok"].take())
        .map_err(|e| Error::data(format!("cannot read the cart: {e}")))
}

fn ready(browser: &mut Browser, script: &str, store: &str) -> Result<()> {
    match browser.wait_for(script, PATIENCE)? {
        Some(_) => Ok(()),
        None => Err(Error::data(format!(
            "the cart page of {store} did not load"
        ))),
    }
}

/// Treichel runs on VTEX. Its store has no conditional write. Adding names a SKU and keeps the larger quantity.
/// Lowering names a line number, so it reads the cart just before. `fill` then compares the whole cart.
pub struct TreichelCart<'a, H> {
    browser: &'a mut Browser,
    http: H,
    cep: Option<String>,
}

const TREICHEL_CART: &str = "https://delivery.atacadotreichel.com.br/checkout/#/cart";

impl<'a, H: Http> TreichelCart<'a, H> {
    pub fn open(browser: &'a mut Browser, http: H, cep: Option<String>) -> Result<Self> {
        browser.go(TREICHEL_CART)?;
        ready(browser, "!!window.vtexjs?.checkout?.orderForm", "Treichel")?;
        Ok(TreichelCart { browser, http, cep })
    }
}

impl<H: Http> Cart for TreichelCart<'_, H> {
    fn read(&mut self) -> Result<HeldItems> {
        let rows = ask(
            self.browser,
            "const form = await json('/api/checkout/pub/orderForm')
            return form.items.filter(item => !item.isGift).map(item => ({sku: item.id, amount: item.quantity * 1000,
                total: Math.round(item.priceDefinition?.total ?? item.sellingPrice * item.quantity)}))",
        )?;
        Ok(held(rows))
    }

    fn change(&mut self, item: &Item, have: i64) -> Result<()> {
        let (sku, want) = (json!(item.product.sku), item.packs);
        let raise = have < self.amount(item);
        ask::<bool>(
            self.browser,
            &format!(
                "const form = await json('/api/checkout/pub/orderForm')
                const lines = form.items.map((item, index) => ({{...item, index}})).filter(item => item.id === {sku} && !item.isGift)
                if (lines.length > 1) throw Error('the cart has this product twice. Correct it on the website')
                const send = (action, change) => json('/api/checkout/pub/orderForm/' + form.orderFormId + action, {{
                    method: 'POST', headers: {{'Content-Type': 'application/json'}}, body: JSON.stringify({{orderItems: [change]}})}})
                if ({raise}) await send('/items', {{id: {sku}, quantity: {want}, seller: '1'}})
                else if (lines.length) await send('/items/update', {{index: lines[0].index, quantity: {want}}})
                return true"
            ),
        )?;
        Ok(())
    }

    fn fee(&mut self, items: &[Item]) -> Result<Option<Money>> {
        let Some(cep) = &self.cep else {
            return Ok(None);
        };
        let items: Vec<(&str, u32)> = items
            .iter()
            .map(|item| (item.product.sku.as_str(), item.packs))
            .collect();
        Ok(Some(delivery::treichel(&self.http, cep, &items)?.0.fee))
    }

    fn show(&mut self) -> Result<()> {
        self.browser.reload()
    }
}

/// Nicolini runs on WooCommerce.
pub struct NicoliniCart<'a> {
    browser: &'a mut Browser,
    neighbourhood: Option<String>,
}

const NICOLINI_API: &str = "/wp-json/wc/store/v1/cart";

impl<'a> NicoliniCart<'a> {
    pub fn open(browser: &'a mut Browser, neighbourhood: Option<String>) -> Result<Self> {
        browser.go("https://pelotas.supernicolini.com.br/carrinho/")?;
        ready(
            browser,
            "location.host === 'pelotas.supernicolini.com.br' && document.readyState === 'complete'",
            "Nicolini",
        )?;
        Ok(NicoliniCart {
            browser,
            neighbourhood,
        })
    }
}

impl Cart for NicoliniCart<'_> {
    fn advice(&self) -> &'static str {
        " Choose your neighbourhood there, because the store selects another one."
    }

    fn read(&mut self) -> Result<HeldItems> {
        let rows = ask(
            self.browser,
            &format!(
                "const cart = await json('{NICOLINI_API}')
                return cart.items.map(item => ({{sku: String(item.id), amount: item.quantity * 1000,
                    total: Number(item.totals.line_total) + Number(item.totals.line_total_tax)}}))"
            ),
        )?;
        Ok(held(rows))
    }

    fn change(&mut self, item: &Item, _: i64) -> Result<()> {
        let (sku, want) = (json!(item.product.sku), item.packs);
        ask::<bool>(
            self.browser,
            &format!(
                "const answer = await fetch('{NICOLINI_API}'), cart = await answer.json()
                const line = cart.items.find(item => String(item.id) === {sku})
                const send = (action, change) => json('{NICOLINI_API}' + action, {{method: 'POST',
                    headers: {{'Content-Type': 'application/json', Nonce: answer.headers.get('Nonce')}}, body: JSON.stringify(change)}})
                if (line) await send('/update-item', {{key: line.key, quantity: {want}}})
                else await send('/add-item', {{id: Number({sku}), quantity: {want}}})
                return true"
            ),
        )?;
        Ok(())
    }

    fn fee(&mut self, _: &[Item]) -> Result<Option<Money>> {
        let Some(neighbourhood) = &self.neighbourhood else {
            return Ok(None);
        };
        let cart: Value = ask(
            self.browser,
            &format!("return await json('{NICOLINI_API}')"),
        )?;
        delivery::nicolini_fee(&cart, neighbourhood).map(Some)
    }

    fn show(&mut self) -> Result<()> {
        self.browser.reload()
    }
}

/// Peruzzo keeps the cart with the account, so the user has to be signed in.
pub struct PeruzzoCart<'a> {
    browser: &'a mut Browser,
}

const PERUZZO: &str = "https://www.compreperuzzo.com.br/pelotas";
/// The page with the cart. The steps of the checkout come after it.
const PERUZZO_CART: &str = "https://www.compreperuzzo.com.br/pelotas/checkout/carrinho";

/// Asks the store in the page. The script asks only for products, amounts and the ID of the address.
fn peruzzo<T: DeserializeOwned>(browser: &mut Browser, body: &str) -> Result<T> {
    ask(
        browser,
        &format!(
            "const shop = async (query, variables) => {{
                const answer = await json('/api/new-web/graphql', {{method: 'POST', headers: {{'Content-Type': 'application/json'}},
                    body: JSON.stringify({{query, variables: {{storeId: '3', ...variables}}}})}})
                if (answer.errors) throw Error(answer.errors[0].message)
                return answer.data
            }}
            {body}"
        ),
    )
}

impl<'a> PeruzzoCart<'a> {
    pub fn open(browser: &'a mut Browser) -> Result<Self> {
        browser.go(PERUZZO)?;
        // The page itself renews an old sign-in while it loads.
        let signed_in = "location.host === 'www.compreperuzzo.com.br' && fetch('/api/new-web/graphql', {method: 'POST',
            headers: {'Content-Type': 'application/json'}, body: JSON.stringify({variables: {storeId: '3'},
            query: 'query Cart($storeId: ID!) { cart(storeId: $storeId) { quantityOfItems } }'})})
            .then(answer => answer.json()).then(answer => !!answer.data?.cart)";
        match browser.wait_for(signed_in, Duration::from_secs(10))? {
            Some(_) => Ok(PeruzzoCart { browser }),
            None => Err(Error::input(
                "nobody is signed in to Peruzzo. Run: groceries login peruzzo",
            )),
        }
    }

    /// The delivery rule for the address of the account. None as `items` means any order.
    pub fn delivery(&mut self, items: Option<Money>) -> Result<Delivery> {
        let answer: Value = peruzzo(
            self.browser,
            "const {cart} = await shop('query Cart($storeId: ID!) { cart(storeId: $storeId) { deliveryAddress { id } } }')
            let addressId = cart?.deliveryAddress?.id
            if (!addressId) {
                const {me} = await shop('query Me { me { addresses { id main } } }')
                addressId = (me.addresses.find(address => address.main) ?? me.addresses[0])?.id
            }
            if (!addressId) throw Error('the account has no address. Add one on the website')
            const {deliverySimulation} = await shop(`query DeliverySimulation($storeId: ID!, $addressId: ID!) {
                deliverySimulation(storeId: $storeId, addressId: $addressId) { deliveries {
                    minOrderPrice minValueForFreeDelivery standardPrice deliveryValues { from to price } } } }`, {addressId})
            return deliverySimulation",
        )?;
        delivery::peruzzo(&answer, items)
    }
}

impl Cart for PeruzzoCart<'_> {
    fn amount(&self, item: &Item) -> i64 {
        i64::from(item.packs) * item.weight()
    }

    fn read(&mut self) -> Result<HeldItems> {
        let rows = peruzzo(
            self.browser,
            "const {cart} = await shop('query Cart($storeId: ID!) { cart(storeId: $storeId) { cartItems { quantity price product { id } } } }')
            return (cart?.cartItems ?? []).map(item => ({sku: item.product.id, amount: Math.round(item.quantity * 1000), total: Math.round(item.price * item.quantity * 100)}))",
        )?;
        Ok(held(rows))
    }

    fn change(&mut self, item: &Item, _: i64) -> Result<()> {
        let data = json!({"productId": item.product.sku, "quantity": self.amount(item) as f64 / 1000.0, "storeId": "3"});
        peruzzo::<bool>(
            self.browser,
            &format!(
                "await shop(`mutation AddOrUpdateCartItem($data: AddOrUpdateCartItemInput!) {{
                    addOrUpdateCartItem(data: $data) {{ cartItem {{ id }} }} }}`, {{data: {data}}})
                return true"
            ),
        )?;
        Ok(())
    }

    fn fee(&mut self, items: &[Item]) -> Result<Option<Money>> {
        let order: Money = items.iter().map(|item| item.total).sum();
        let delivery = self.delivery(Some(order))?;
        Ok(delivery.cost(order))
    }

    fn show(&mut self) -> Result<()> {
        self.browser.go(PERUZZO_CART)
    }
}

/// Stok Center keeps the cart with the account, so the user has to be signed in.
pub struct StokCart<'a> {
    browser: &'a mut Browser,
}

/// The page with the cart. The checkout comes after it.
const STOK_CART: &str = "https://www.stokonline.com.br/carrinho";

/// Asks the store in the page, as the customer. The script gives back only products, amounts and delivery services.
fn stok_shop<T: DeserializeOwned>(browser: &mut Browser, body: &str) -> Result<T> {
    ask(
        browser,
        &format!(
            "{}
            const shop = async (url, options) => (await json(url, {{headers: headers('cliente-token'), ...options}})).data
            {body}",
            stok::HEADERS
        ),
    )
}

impl<'a> StokCart<'a> {
    pub fn open(browser: &'a mut Browser) -> Result<Self> {
        browser.go(stok::HOST)?;
        match browser.wait_for(stok::SIGNED_IN, Duration::from_secs(15))? {
            Some(_) => Ok(StokCart { browser }),
            None => Err(Error::input(
                "nobody is signed in to Stok Center. Run: groceries login stok-center",
            )),
        }
    }

    /// The fee and the first delivery window for the address of the account, for an order of this many units.
    pub fn delivery(&mut self, units: u32) -> Result<(Delivery, Option<String>)> {
        let services: Value = stok_shop(
            self.browser,
            &format!(
                "const addresses = await shop('{}')
                const address = addresses.find(address => address.principal) ?? addresses[0]
                if (!address) throw Error('the account has no address. Add one on the website')
                const services = await shop('{}/compras/checkout/calcular_frete/endereco/' + address.id + '/total_itens/{units}?peso_itens=0&tipo_cliente=1')
                return services.map(({{frete, retirada_loja, exclusivo_televendas, data_entrega}}) => ({{frete, retirada_loja, exclusivo_televendas, data_entrega}}))",
                stok::ADDRESSES,
                stok::API
            ),
        )?;
        delivery::stok(&services)
    }
}

impl Cart for StokCart<'_> {
    fn read(&mut self) -> Result<HeldItems> {
        // A set of products has no product ID of its own.
        let rows = stok_shop(
            self.browser,
            &format!(
                "const cart = await shop('{}/carrinhos')
                return (cart?.itens ?? []).map(item => ({{sku: item.tipo === 1 ? String(item.produto_id) : 'set ' + item.item_id,
                    amount: item.quantidade * 1000, total: Math.round(item.preco * item.quantidade * 100)}}))",
                stok::API
            ),
        )?;
        Ok(held(rows))
    }

    fn change(&mut self, item: &Item, _: i64) -> Result<()> {
        let id: u64 = item
            .product
            .sku
            .parse()
            .map_err(|_| Error::data("the Stok Center SKU is not a number"))?;
        let data = json!({"mercadoria_id": id, "quantidade": item.packs, "tipo": 1});
        stok_shop::<bool>(
            self.browser,
            &format!(
                "await shop('{}/carrinhos/atualizar_item/omnichannel', {{method: 'POST', body: JSON.stringify({data})}})
                return true",
                stok::API
            ),
        )?;
        Ok(())
    }

    fn fee(&mut self, items: &[Item]) -> Result<Option<Money>> {
        let units = items.iter().map(|item| item.packs).sum();
        Ok(Some(self.delivery(units)?.0.fee))
    }

    fn show(&mut self) -> Result<()> {
        self.browser.go(STOK_CART)
    }
}

/// Guanabara keeps the cart of a visitor in the page, where both branches share it. A customer has one cart per branch
/// with the account. This uses the buttons of the shop, because they work for both.
pub struct GuanabaraCart<'a> {
    browser: &'a mut Browser,
    branch: StoreId,
}

const GUANABARA: &str = "https://smguanabaraonline.com.br/";

/// True when a customer is signed in. The page renews this cookie by itself.
const GUANABARA_CUSTOMER: &str = "/(^|; )at=/.test(document.cookie)";

/// Asks the store in the page, as the customer. The script asks only for products, amounts, delivery windows and the
/// ID of the address.
fn guanabara_shop<T: DeserializeOwned>(browser: &mut Browser, body: &str) -> Result<T> {
    ask(
        browser,
        &format!(
            "const shop = async (query, variables) => {{
                const token = decodeURIComponent(document.cookie.match(/(?:^|; )at=([^;]*)/)?.[1] ?? '')
                const answer = await json('https://api.smguanabaraonline.com.br/storefront/graphql', {{method: 'POST',
                    headers: {{'Content-Type': 'application/json', Authorization: 'Bearer ' + token, sessionId: window.SESSION_ID}},
                    body: JSON.stringify({{query, variables}})}})
                if (answer.errors) throw Error(answer.errors[0].message)
                return answer.data
            }}
            {body}"
        ),
    )
}

/// Finds a button and gives the point to click. Closes a notice that covers it, and refuses optional cookies.
/// FIND is JavaScript that picks one of the visible `buttons`.
fn point(find: &str) -> String {
    format!(
        "(() => {{
            const buttons = [...document.querySelectorAll('button')].filter(button => button.offsetParent)
            const says = text => buttons.findIndex(button => button.innerText.replace(/\\s+/g, ' ').trim().startsWith(text))
            const button = {find}
            if (!button) return null
            button.scrollIntoView({{block: 'center', behavior: 'instant'}})
            const box = button.getBoundingClientRect(), x = box.x + box.width / 2, y = box.y + box.height / 2
            let top = document.elementFromPoint(x, y)
            if (button.contains(top)) return [x, y]
            while (top && getComputedStyle(top).position !== 'fixed') top = top.parentElement
            const cover = top?.querySelector('button') ? top : top?.parentElement
            const close = [...(cover?.querySelectorAll('button') ?? [])]
            const pick = close.find(b => b.innerText.trim() === 'Recusar') ?? close.find(b => b.ariaLabel === 'Fechar') ?? (close.length === 1 ? close[0] : null)
            pick?.click()
            return null
        }})()"
    )
}

/// The buttons for the quantity come just before "Adicionar à lista".
const PLUS: &str = "buttons[says('Adicionar ao carrinho')] ?? (says('Adicionar à lista') > 1 ? buttons[says('Adicionar à lista') - 1] : null)";
const MINUS: &str = "says('Adicionar ao carrinho') < 0 && says('Adicionar à lista') > 1 ? buttons[says('Adicionar à lista') - 2] : null";

impl<'a> GuanabaraCart<'a> {
    pub fn open(browser: &'a mut Browser, branch: StoreId) -> Result<Self> {
        choose_branch(browser, branch)?;
        browser.go(GUANABARA)?;
        ready(
            browser,
            "location.host === 'smguanabaraonline.com.br' && document.readyState === 'complete'",
            "Guanabara",
        )?;
        Ok(GuanabaraCart { browser, branch })
    }

    /// The fee and the first free window for the address of the account. None when nobody is signed in.
    pub fn delivery(&mut self) -> Result<Option<(Delivery, Option<String>)>> {
        let answer: Option<(Value, Value)> = guanabara_shop(
            self.browser,
            &format!(
                "if (!{GUANABARA_CUSTOMER}) return null
                const storeId = '{}'
                const {{customerViewer}} = await shop(`query Area($storeId: ID!) {{ customerViewer {{ id defaultAddress {{ id
                    deliveryArea(storeId: $storeId) {{ id price minFreeDeliveryPerArea {{ active minOrderValueFreeDelivery }}
                        deliveryFeePerArea {{ active deliveryFee }} }} }} }} }}`, {{storeId}})
                const address = customerViewer?.defaultAddress
                if (!address) throw Error('the account has no address. Add one on the website')
                const {{publicViewer}} = await shop(`query Windows($storeId: ID!, $addressId: ID, $deliveryType: DeliveryType!) {{
                    publicViewer(storeId: $storeId) {{ id schedules(storeId: $storeId, addressId: $addressId, deliveryType: $deliveryType) {{
                        date schedules {{ endTime disabled }} }} }} }}`, {{storeId, addressId: address.id, deliveryType: 'DELIVERY'}})
                return [address.deliveryArea, publicViewer.schedules ?? []]",
                shop_id(self.branch)
            ),
        )?;
        answer
            .map(|(area, days)| delivery::guanabara(self.branch, &area, &days))
            .transpose()
    }

    fn click(&mut self, find: &str) -> Result<()> {
        let found = self.browser.wait_for(&point(find), PATIENCE)?;
        let (x, y) = found
            .and_then(|p| Some((p[0].as_f64()?, p[1].as_f64()?)))
            .ok_or_else(|| Error::data("the page has no button for the cart"))?;
        self.browser.click(x, y)
    }

    fn amount_of(&mut self, sku: &str) -> Result<i64> {
        Ok(self.read()?.get(sku).map_or(0, |held| held.amount))
    }
}

impl Cart for GuanabaraCart<'_> {
    fn amount(&self, item: &Item) -> i64 {
        i64::from(item.packs) * item.weight()
    }

    fn read(&mut self) -> Result<HeldItems> {
        let shop = shop_id(self.branch);
        let rows = guanabara_shop(
            self.browser,
            &format!(
                "if ({GUANABARA_CUSTOMER}) {{
                    const {{customerViewer}} = await shop(`query Cart($storeId: ID!) {{ customerViewer {{ id
                        customerCart(storeId: $storeId) {{ id items {{ id quantity total product {{ id }} }} }} }} }}`, {{storeId: '{shop}'}})
                    return (customerViewer.customerCart?.items ?? []).map(item => ({{sku: String(item.product.id),
                        amount: Math.round(item.quantity * 1000), total: Math.round(item.total * 100)}}))
                }}
                const cart = JSON.parse(localStorage.getItem('cart') ?? 'null')
                if (!cart?.items?.length) return []
                if (String(cart.storeId) !== '{shop}') throw Error('the cart belongs to another branch of Guanabara. Empty it on the website first')
                return cart.items.map(item => ({{sku: String(item.product.id), amount: Math.round(item.quantity * 1000), total: Math.round(item.total * 100)}}))"
            ),
        )?;
        Ok(held(rows))
    }

    fn change(&mut self, item: &Item, have: i64) -> Result<()> {
        let want = self.amount(item);
        self.browser.go(&item.product.url)?;
        let mut have = have;
        // One click changes the amount by one pack. The spare clicks cover a click that the page did not take.
        let clicks = (want - have).abs() / item.weight().max(1) + 5;
        for _ in 0..clicks {
            if have == want {
                return Ok(());
            }
            self.click(if have < want { PLUS } else { MINUS })?;
            for _ in 0..15 {
                std::thread::sleep(Duration::from_millis(100));
                let now = self.amount_of(&item.product.sku)?;
                if now != have {
                    have = now;
                    break;
                }
            }
        }
        if have == want {
            Ok(())
        } else {
            Err(Error::data("the shop did not take the quantity"))
        }
    }

    fn fee(&mut self, items: &[Item]) -> Result<Option<Money>> {
        let order: Money = items.iter().map(|item| item.total).sum();
        Ok(self
            .delivery()?
            .and_then(|(delivery, _)| delivery.cost(order)))
    }

    fn show(&mut self) -> Result<()> {
        self.browser.go(GUANABARA)?;
        // A notice can open over the cart panel, so check that the panel is there.
        for _ in 0..4 {
            self.click("buttons.find(button => /Ver carrinho/.test(button.innerText))")?;
            let open = "[...document.querySelectorAll('button')].some(button => button.offsetParent && /Finalizar compra/.test(button.innerText))";
            if self
                .browser
                .wait_for(open, Duration::from_secs(3))?
                .is_some()
            {
                return Ok(());
            }
        }
        // The cart is right. Only the panel stayed closed, and the user can open it.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_up_two_lines_of_one_product() {
        let row = |sku: &str, amount, total| Row {
            sku: sku.into(),
            amount,
            total: Money(total),
        };
        let cart = held(vec![
            row("1", 1000, 500),
            row("2", 300, 269),
            row("1", 2000, 1000),
        ]);
        assert_eq!(
            cart["1"],
            Held {
                amount: 3000,
                total: Money(1500)
            }
        );
        assert_eq!(cart["2"].amount, 300);
    }
}
