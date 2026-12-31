//! Fake stores for the tests and for a demo: one server on this computer that speaks the API of every shop as strictly
//! as the real one. It knows only catalogues, fees and carts. Every other request is unknown and fails the test, so the
//! tests prove that the tool never asks for more.
//!
//! The server gets a request for https://HOST/PATH as /HOST/PATH. The paths that start with /_ control the stores.

// Each program with this module uses another part of it.
#![allow(dead_code)]

mod graphql;
mod nicolini;
mod osuper;
mod peruzzo;
mod pictures;
pub mod products;
mod stok;
mod treichel;

use groceries::{money::Money, product::StoreId};
pub use products::Product;
use products::decimal;
use serde_json::{Map, Value, json};
use std::{
    io::Write,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU32, Ordering},
    },
    thread::{self, JoinHandle},
};
use tiny_http::{Header, Response, Server};

/// Every cookie value, cart number and personal detail has this text, so a test can look for it in every output.
pub const SECRET: &str = "5ec2e7";

/// The hosts of the pictures. Stok Center builds the address of a picture itself.
const PICTURES: [&str; 2] = [
    "pictures.example",
    "produto-assets-vipcommerce-com-br.br-se1.magaluobjects.com",
];

/// A new number for a cart or a sign-in, with 32 hexadecimal digits.
fn secret() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    format!("{SECRET}{:026x}", NEXT.fetch_add(1, Ordering::Relaxed))
}

/// A sign-in in the form that most shops use. Nobody signed it.
fn token() -> String {
    format!("eyJ{}.e30.fake", secret())
}

/// The running stores. They stop when this goes out of scope, and then an unknown request fails the test.
pub struct Stores {
    address: String,
    server: Arc<Server>,
    state: Arc<Mutex<State>>,
    thread: Option<JoinHandle<()>>,
}

impl Stores {
    pub fn start() -> Stores {
        let server = Arc::new(Server::http("127.0.0.1:0").expect("this computer has a free port"));
        let state = Arc::new(Mutex::new(State::new()));
        let thread = thread::spawn({
            let (server, state) = (server.clone(), state.clone());
            move || {
                server
                    .incoming_requests()
                    .for_each(|request| serve(request, &state))
            }
        });
        Stores {
            address: format!("http://{}", server.server_addr()),
            server,
            state,
            thread: Some(thread),
        }
    }

    /// The value for GROCERIES_STORES_URL.
    pub fn address(&self) -> &str {
        &self.address
    }

    fn now(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("the stores did not crash")
    }

    /// The same as GET /_state.
    pub fn state(&self) -> Value {
        self.now().json()
    }

    /// The Cookie header of a customer who is signed in now. Empty for Nicolini, which has no accounts.
    pub fn cookies(&self, store: StoreId) -> String {
        self.now().site(store).shop.cookies()
    }

    /// Every request to the website of a store so far, with its body. The branches of Guanabara share a website.
    pub fn requests(&self, store: StoreId) -> Vec<String> {
        let mut state = self.now();
        let hosts = state.site(store).hosts;
        let is_here = |text: &&String| hosts.iter().any(|host| text.contains(host));
        state.requests.iter().filter(is_here).cloned().collect()
    }

    /// How many requests changed a cart so far.
    pub fn changes(&self) -> usize {
        let shelves = |site: &Site| {
            site.shelves
                .iter()
                .map(|shelf| shelf.changes)
                .sum::<usize>()
        };
        self.now().sites.iter().map(shelves).sum()
    }

    /// In centavos, for one unit or one kilogram.
    pub fn set_price(&self, store: StoreId, sku: &str, price: i64) {
        let set = self.now().set(store, sku, Some(price), None);
        set.expect("the store has the product");
    }

    /// In units. The store does not sell a product without stock.
    pub fn set_stock(&self, store: StoreId, sku: &str, stock: i64) {
        let set = self.now().set(store, sku, None, Some(stock));
        set.expect("the store has the product");
    }

    /// In centavos.
    pub fn set_fee(&self, store: StoreId, fee: i64) {
        self.now().shelf(store).fee = fee;
    }

    /// The user changes the cart on the website, in units or kilograms. Zero takes the product out. At Nicolini, the
    /// tool has to open a cart first.
    pub fn put(&self, store: StoreId, sku: &str, quantity: i64) {
        self.now().shelf(store).cart().put(sku, quantity * 1000);
    }

    /// The user pays on the website.
    pub fn pay(&self, store: StoreId) {
        self.now().pay(store);
    }

    /// The user empties the cart on the website.
    pub fn empty(&self, store: StoreId) {
        self.now().shelf(store).cart().lines.clear();
    }

    /// The website of the store answers everything with HTTP 403.
    pub fn refuse(&self, store: StoreId) {
        self.now().site(store).trouble = Some(Trouble::Refuses);
    }

    /// The website of the store gives no answer that a client can read.
    pub fn silence(&self, store: StoreId) {
        self.now().site(store).trouble = Some(Trouble::Silent);
    }

    /// The website of the store works again.
    pub fn allow(&self, store: StoreId) {
        self.now().site(store).trouble = None;
    }

    /// Every address with this text gives HTTP 500 from now on.
    pub fn break_page(&self, address: &str) {
        self.now().broken = Some(address.to_string());
    }

    /// The access token of the customer stops working. At Treichel and Nicolini, the number of the cart does.
    pub fn expire(&self, store: StoreId) {
        self.now().site(store).shop.expire();
    }

    /// Fails when somebody asked for something that is not a catalogue, a fee or a cart.
    pub fn check(&self) {
        let unknown = self.now().unknown.join("\n  ");
        assert!(
            unknown.is_empty(),
            "the stores do not know these requests:\n  {unknown}"
        );
    }
}

impl Drop for Stores {
    fn drop(&mut self) {
        self.server.unblock();
        let ended = self.thread.take().map(JoinHandle::join);
        if !thread::panicking() {
            assert!(matches!(ended, Some(Ok(()))), "the stores crashed");
            self.check();
        }
    }
}

/// What a store gets.
struct Request {
    method: String,
    /// The address without https://.
    url: String,
    host: String,
    path: String,
    query: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Request {
    fn read(request: &mut tiny_http::Request) -> Request {
        let mut body = String::new();
        // Without its body, the request is unknown.
        let _ = request.as_reader().read_to_string(&mut body);
        let url = request.url().trim_start_matches('/');
        let (page, query) = url.split_once('?').unwrap_or((url, ""));
        let (host, path) = page.split_at(page.find('/').unwrap_or(page.len()));
        let headers = request.headers().iter();
        Request {
            method: request.method().to_string(),
            url: url.into(),
            host: host.into(),
            path: path.into(),
            query: query.into(),
            headers: headers
                .map(|header| (header.field.to_string(), header.value.to_string()))
                .collect(),
            body,
        }
    }

    fn parts(&self) -> Vec<&str> {
        self.path.trim_matches('/').split('/').collect()
    }

    fn header(&self, name: &str) -> Option<&str> {
        let mut headers = self.headers.iter();
        let found = headers.find(|(header, _)| header.eq_ignore_ascii_case(name));
        found.map(|(_, value)| value.as_str())
    }

    fn cookie(&self, name: &str) -> Option<&str> {
        value(self.header("Cookie")?, "; ", name)
    }

    /// One value of the address: "2" for "page" in "?page=2&limit=100".
    fn value(&self, name: &str) -> Option<&str> {
        value(&self.query, "&", name)
    }

    fn json(&self) -> Option<Value> {
        serde_json::from_str(&self.body).ok()
    }

    fn text(&self) -> String {
        format!("{} {} {}", self.method, self.url, self.body)
    }
}

fn value<'a>(text: &'a str, between: &str, name: &str) -> Option<&'a str> {
    text.split(between)
        .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
}

struct Answer {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: String,
}

impl Answer {
    fn new(status: u16, kind: &str, body: impl Into<String>) -> Answer {
        Answer {
            status,
            headers: vec![("Content-Type", kind.into())],
            body: body.into(),
        }
    }

    fn json(status: u16, body: Value) -> Answer {
        Answer::new(status, "application/json", body.to_string())
    }

    fn html(body: String) -> Answer {
        Answer::new(200, "text/html; charset=utf-8", body)
    }

    fn empty(status: u16) -> Answer {
        Answer::new(status, "text/plain", "")
    }
}

/// Amounts are in thousandths, because some stores count kilograms.
#[derive(Default)]
struct Cart {
    lines: Vec<(String, i64)>,
}

impl Cart {
    fn amount(&self, sku: &str) -> i64 {
        let line = self.lines.iter().find(|(known, _)| known == sku);
        line.map_or(0, |(_, amount)| *amount)
    }

    /// Changes the amount of one product. Zero takes it out.
    fn put(&mut self, sku: &str, amount: i64) {
        match self.lines.iter().position(|(known, _)| known == sku) {
            Some(line) if amount == 0 => drop(self.lines.remove(line)),
            Some(line) => self.lines[line].1 = amount,
            None if amount == 0 => {}
            None => self.lines.push((sku.into(), amount)),
        }
    }
}

/// One store: what it sells, what it charges for the delivery, and its carts.
struct Shelf {
    store: StoreId,
    products: Vec<Product>,
    fee: i64,
    carts: Vec<Cart>,
    /// The cart of the customer, or the one that a visitor opened last.
    open: usize,
    changes: usize,
}

impl Shelf {
    fn cart(&mut self) -> &mut Cart {
        &mut self.carts[self.open]
    }

    fn product(&self, sku: &str) -> Option<&Product> {
        self.products.iter().find(|product| product.sku == sku)
    }

    /// The departments in the order of the products.
    fn departments(&self) -> Vec<&'static str> {
        let mut found = Vec::new();
        for product in &self.products {
            if !found.contains(&product.department) {
                found.push(product.department);
            }
        }
        found
    }

    fn department(&self, name: &str) -> Vec<&Product> {
        let products = self.products.iter();
        products
            .filter(|product| product.department == name)
            .collect()
    }
}

/// The accounts and the API of one website.
trait Shop: Send {
    /// None means that the shop has no such request.
    fn answer(&mut self, shelves: &mut [Shelf], request: &Request) -> Option<Answer>;

    /// The Cookie header of the customer.
    fn cookies(&self) -> String;

    /// The customer gets another access token, and the old one stops working.
    fn expire(&mut self);

    /// What an amount of a product costs in the cart, in centavos.
    fn total(&self, product: &Product, amount: i64) -> i64 {
        product.total(amount)
    }

    /// What an order does with the cart.
    fn pay(&mut self, shelf: &mut Shelf) {
        shelf.cart().lines.clear();
    }

    /// The lines of a cart, for a test and for the page of the shop.
    fn lines(&self, shelf: &Shelf, cart: &Cart) -> Vec<Value> {
        let line = |(sku, amount): &(String, i64)| {
            let product = shelf
                .product(sku)
                .expect("the store sells what is in a cart");
            let quantity = match amount % 1000 {
                0 => json!(amount / 1000),
                _ => json!(decimal(*amount)),
            };
            json!({"sku": sku, "name": product.name, "quantity": quantity, "total": self.total(product, *amount)})
        };
        cart.lines.iter().map(line).collect()
    }

    /// The page that the link to a cart opens. Only a browser gets it, because the tool has no business on a page.
    fn page(&self, request: &Request, carts: &[(&Shelf, &Cart)]) -> Option<Answer> {
        if request.header("User-Agent") == Some("grocery-compare/1.0") {
            return None;
        }
        let mut page = String::from(
            "<!doctype html><html lang='en'><meta charset='utf-8'><title>Test shop</title><link rel='icon' href='data:,'>\
             <style>body{font:16px/1.5 sans-serif;max-width:640px;margin:40px auto}table{width:100%}td{border-top:1px solid #ddd}</style>\
             <p>Test shop</p>",
        );
        for (shelf, cart) in carts {
            page += &format!("<h1>{}</h1><table>", shelf.store.name());
            let mut sum = Money::ZERO;
            for line in self.lines(shelf, cart) {
                let total = Money(line["total"].as_i64().unwrap_or_default());
                sum += total;
                page += &format!(
                    "<tr><td>{}</td><td>{}</td><td>{total}</td></tr>",
                    line["name"].as_str().unwrap_or_default(),
                    line["quantity"]
                );
            }
            page += &format!("</table><p>Total {sum}</p>");
        }
        Some(Answer::html(page))
    }
}

#[derive(Clone, Copy)]
enum Trouble {
    Refuses,
    Silent,
}

struct Site {
    hosts: &'static [&'static str],
    shelves: Vec<Shelf>,
    shop: Box<dyn Shop>,
    trouble: Option<Trouble>,
}

impl Site {
    fn new(hosts: &'static [&'static str], stores: &[StoreId], shop: impl Shop + 'static) -> Site {
        let shelf = |store: &StoreId| Shelf {
            store: *store,
            products: products::catalog(*store),
            fee: products::fee(*store),
            carts: vec![Cart::default()],
            open: 0,
            changes: 0,
        };
        Site {
            hosts,
            shelves: stores.iter().map(shelf).collect(),
            shop: Box::new(shop),
            trouble: None,
        }
    }
}

struct State {
    sites: Vec<Site>,
    /// Every request to a store.
    requests: Vec<String>,
    unknown: Vec<String>,
    /// A part of the addresses that give HTTP 500.
    broken: Option<String>,
}

impl State {
    fn new() -> State {
        State {
            sites: vec![
                treichel::site(),
                osuper::guanabara(),
                osuper::gb_mix(),
                nicolini::site(),
                peruzzo::site(),
                stok::site(),
            ],
            requests: Vec::new(),
            unknown: Vec::new(),
            broken: None,
        }
    }

    fn site(&mut self, store: StoreId) -> &mut Site {
        let is_here = |site: &&mut Site| site.shelves.iter().any(|shelf| shelf.store == store);
        let site = self.sites.iter_mut().find(is_here);
        site.expect("every store has a website")
    }

    fn shelf(&mut self, store: StoreId) -> &mut Shelf {
        let mut shelves = self.site(store).shelves.iter_mut();
        let shelf = shelves.find(|shelf| shelf.store == store);
        shelf.expect("every store has a shelf")
    }

    fn pay(&mut self, store: StoreId) {
        let site = self.site(store);
        let shelf = site.shelves.iter_mut().find(|shelf| shelf.store == store);
        site.shop.pay(shelf.expect("every store has a shelf"));
    }

    /// None when the store does not have the product.
    fn set(
        &mut self,
        store: StoreId,
        sku: &str,
        price: Option<i64>,
        stock: Option<i64>,
    ) -> Option<()> {
        let mut products = self.shelf(store).products.iter_mut();
        let product = products.find(|product| product.sku == sku)?;
        product.price = price.unwrap_or(product.price);
        product.stock = stock.unwrap_or(product.stock);
        Some(())
    }

    fn json(&self) -> Value {
        let mut carts = Map::new();
        for site in &self.sites {
            for shelf in &site.shelves {
                let lines = site.shop.lines(shelf, &shelf.carts[shelf.open]);
                carts.insert(shelf.store.slug().into(), lines.into());
            }
        }
        json!({"carts": carts, "unknown": self.unknown, "requests": self.requests.len()})
    }

    /// What a browser test can do. The Rust tests call the methods of `Stores`.
    fn control(&mut self, request: &Request) -> Option<Answer> {
        let store = request.path.trim_matches('/').parse::<StoreId>().ok();
        match (request.method.as_str(), request.host.as_str(), store) {
            ("GET", "_state", None) => return Some(Answer::json(200, self.json())),
            ("GET", "_cookies", Some(store)) => {
                let cookies = self.site(store).shop.cookies();
                return Some(Answer::new(200, "text/plain", cookies));
            }
            ("POST", "_set", None) => {
                let change = request.json()?;
                self.set(
                    change["store"].as_str()?.parse().ok()?,
                    change["sku"].as_str()?,
                    change["price"].as_i64(),
                    change["stock"].as_i64(),
                )?;
            }
            ("POST", "_pay", Some(store)) => self.pay(store),
            ("POST", "_empty", Some(store)) => self.shelf(store).cart().lines.clear(),
            ("POST", "_refuse", Some(store)) => self.site(store).trouble = Some(Trouble::Refuses),
            ("POST", "_allow", Some(store)) => self.site(store).trouble = None,
            ("POST", "_expire", Some(store)) => self.site(store).shop.expire(),
            _ => return None,
        }
        Some(Answer::json(200, json!({})))
    }

    /// None means that the store does not answer.
    fn answer(&mut self, request: &Request) -> Option<Answer> {
        if request.host.starts_with('_') {
            return Some(self.control(request).unwrap_or(Answer::empty(404)));
        }
        if PICTURES.contains(&request.host.as_str())
            && let Some(picture) = pictures::find(&request.path)
        {
            return Some(Answer::new(200, "image/svg+xml", picture));
        }
        let text = request.text();
        self.requests.push(text.clone());
        let mut sites = self.sites.iter_mut();
        let site = sites.find(|site| site.hosts.contains(&request.host.as_str()));
        match site.as_ref().and_then(|site| site.trouble) {
            Some(Trouble::Silent) => return None,
            Some(Trouble::Refuses) => return Some(Answer::empty(403)),
            None => {}
        }
        if self.broken.as_ref().is_some_and(|part| text.contains(part)) {
            return Some(Answer::empty(500));
        }
        // Every shop wants JSON in the body of a request.
        let is_json = request.header("Content-Type") == Some("application/json");
        let answer = site
            .filter(|_| is_json || request.body.is_empty())
            .and_then(|site| site.shop.answer(&mut site.shelves, request));
        Some(answer.unwrap_or_else(|| {
            self.unknown.push(text);
            Answer::empty(404)
        }))
    }
}

fn serve(mut request: tiny_http::Request, state: &Mutex<State>) {
    let asked = Request::read(&mut request);
    let answer = state.lock().expect("no test crashed").answer(&asked);
    let Some(answer) = answer else {
        // This server cannot close a connection, so the client gets something that is not HTTP.
        let mut writer = request.into_writer();
        let _ = writer
            .write_all(b"closed\r\n\r\n")
            .and_then(|()| writer.flush());
        return;
    };
    let mut response = Response::from_string(answer.body).with_status_code(answer.status);
    for (name, value) in answer.headers {
        response.add_header(Header::from_bytes(name, value).expect("the header is valid"));
    }
    // The client can be gone.
    let _ = request.respond(response);
}
