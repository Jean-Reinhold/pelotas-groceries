//! The comparison page. It runs on this computer only, while somebody uses it.

use crate::{
    compare::{Comparison, cost},
    db::{Db, to_json},
    delivery,
    error::{Error, Result},
    money::Money,
    optimize::Delivery,
    product::StoreId,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{
    io::Read,
    time::{Duration, Instant},
};
use tiny_http::{Header, Method, Request, Response, Server};

const FILES: [(&str, &str, &str); 3] = [
    (
        "/",
        "text/html; charset=utf-8",
        include_str!("../web/index.html"),
    ),
    (
        "/app.js",
        "text/javascript; charset=utf-8",
        include_str!("../web/app.js"),
    ),
    (
        "/style.css",
        "text/css; charset=utf-8",
        include_str!("../web/style.css"),
    ),
];

/// The site closes itself after this time without a request. An open page asks every two seconds.
const IDLE: Duration = Duration::from_secs(30 * 60);

pub struct Site {
    server: Server,
    port: u16,
    /// Only a command of the same user knows this word, so no web page can close the site.
    secret: String,
}

/// What the page starts outside the database.
pub struct Actions<'a> {
    /// Fills the carts of the approved plan.
    pub fill: &'a dyn Fn() -> Result<()>,
    /// The address of the filled cart of a store.
    pub link: &'a dyn Fn(StoreId) -> Result<String>,
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name, value).expect("the header is valid")
}

/// What the page shows. The page needs only this one answer.
pub fn data(db: &Db) -> Result<Value> {
    let comparison = match Comparison::load(db) {
        Ok(comparison) => comparison,
        Err(Error::Input(_)) => return Ok(json!({"message": "Your list is empty."})),
        Err(error) => return Err(error),
    };
    let costs: Map<String, Value> = comparison
        .lines
        .iter()
        .map(|line| {
            let stores = line.choices.iter().map(|(store, choice)| {
                (
                    store.slug().to_string(),
                    json!(cost(choice, &comparison.clubs)),
                )
            });
            (line.id.to_string(), Value::Object(stores.collect()))
        })
        .collect();
    let names: Map<String, Value> = StoreId::ALL
        .iter()
        .map(|s| (s.slug().to_string(), s.name().into()))
        .collect();
    let empty = comparison.plans.is_empty() && comparison.incomplete.is_empty();
    let mut data: Value =
        serde_json::from_str(&to_json(&comparison)?).map_err(|e| Error::data(e.to_string()))?;
    data["costs"] = costs.into();
    data["names"] = names.into();
    data["approved"] = json!(
        db.approved()?
            .map(|plan| plan.orders.iter().map(|o| o.store).collect::<Vec<_>>())
    );
    data["fills"] = json!(db.fills()?);
    data["placed"] = json!(db.stores_with_placed()?);
    data["open_clubs"] = json!(
        StoreId::ALL
            .iter()
            .filter(|store| store.club_is_open())
            .collect::<Vec<_>>()
    );
    if empty {
        data["message"] = "No store accepts this list yet. Products are missing, or the order is below the minimum.".into();
    }
    Ok(data)
}

/// Handles the controls of the page.
fn decide(db: &Db, path: &str, text: &str) -> Result<()> {
    #[derive(Deserialize)]
    struct Approve {
        stores: Vec<StoreId>,
        total: i64,
    }
    #[derive(Deserialize)]
    struct Pick {
        line: i64,
        store: Option<StoreId>,
    }
    #[derive(Deserialize)]
    struct Quantity {
        line: i64,
        quantity: u32,
    }
    #[derive(Deserialize)]
    struct Remove {
        line: i64,
    }
    #[derive(Deserialize)]
    struct Club {
        store: StoreId,
        member: bool,
    }
    #[derive(Deserialize)]
    struct Paid {
        store: StoreId,
    }
    #[derive(Deserialize)]
    struct Change {
        store: StoreId,
        fee: String,
        /// Local time, or empty when unknown.
        #[serde(default)]
        arrives: String,
    }
    fn read<'a, T: Deserialize<'a>>(text: &'a str) -> Result<T> {
        serde_json::from_str(text).map_err(|e| Error::input(e.to_string()))
    }
    match path {
        "/approve" => {
            let wanted: Approve = read(text)?;
            db.approve(&wanted.stores, wanted.total)
        }
        "/pick" => {
            let pick: Pick = read(text)?;
            db.pick(pick.line, pick.store)
        }
        "/quantity" => {
            let wanted: Quantity = read(text)?;
            db.set_quantity(wanted.line, wanted.quantity)
        }
        "/remove" => db.remove_line(read::<Remove>(text)?.line),
        "/paid" => db.paid(read::<Paid>(text)?.store),
        "/not-paid" => db.forget_cart(read::<Paid>(text)?.store),
        "/club" => {
            let club: Club = read(text)?;
            let mut clubs = db.clubs()?;
            if club.member {
                clubs.insert(club.store);
            } else {
                clubs.remove(&club.store);
            }
            db.set_clubs(&clubs)
        }
        "/delivery" => {
            let wanted: Change = read(text)?;
            let fee = Money::parse(&wanted.fee)
                .ok_or_else(|| Error::input("Enter a fee such as 9.90."))?;
            db.set_arrival(wanted.store, &wanted.arrives)?;
            // The page changes only the fee. The other rules of the store stay.
            let known = db.deliveries()?.get(&wanted.store).copied();
            db.set_delivery(
                wanted.store,
                &Delivery {
                    fee,
                    assumed: false,
                    by_user: true,
                    ..known.unwrap_or_else(|| delivery::published(wanted.store))
                },
            )
        }
        _ => db.revoke(),
    }
}

impl Site {
    /// Listens on a free port of this computer.
    pub fn new(secret: String) -> Result<Site> {
        let server = Server::http("127.0.0.1:0")
            .map_err(|e| Error::data(format!("cannot start the site: {e}")))?;
        let port = server
            .server_addr()
            .to_ip()
            .map(|address| address.port())
            .unwrap_or_default();
        Ok(Site {
            server,
            port,
            secret,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Answers until a command closes the site, or until nobody uses it.
    pub fn run(&self, db: &Db, actions: &Actions) -> Result<()> {
        let mut last = Instant::now();
        while last.elapsed() < IDLE {
            let Some(request) = self.server.recv_timeout(Duration::from_secs(5))? else {
                continue;
            };
            last = Instant::now();
            if self.answer(request, db, actions) {
                break;
            }
        }
        Ok(())
    }

    /// Returns true when the request closes the site.
    fn answer(&self, mut request: Request, db: &Db, actions: &Actions) -> bool {
        let value = |name: &'static str| {
            request
                .headers()
                .iter()
                .find(|h| h.field.equiv(name))
                .map(|h| h.value.as_str().to_string())
        };
        // Another website can point its own name at this computer. Its requests carry that name.
        let local = value("Host").is_some_and(|host| host == format!("127.0.0.1:{}", self.port));
        let (method, path) = (request.method().clone(), request.url().to_string());
        let (mut status, mut kind, mut body, mut close, mut location) = (
            404,
            "text/plain; charset=utf-8",
            String::from("not found"),
            false,
            None,
        );
        if !local {
            (status, body) = (403, "forbidden".into());
        } else if method == Method::Post && path == "/close" {
            let mut secret = String::new();
            let _ = request.as_reader().take(100).read_to_string(&mut secret);
            close = secret == self.secret;
            (status, body) = if close {
                (200, "closed".into())
            } else {
                (403, "forbidden".into())
            };
        } else if method == Method::Post
            && matches!(
                path.as_str(),
                "/approve"
                    | "/revoke"
                    | "/pick"
                    | "/delivery"
                    | "/quantity"
                    | "/remove"
                    | "/club"
                    | "/paid"
                    | "/not-paid"
            )
        {
            // A form of another website cannot send this origin together with JSON.
            let own = value("Origin")
                .is_some_and(|origin| origin == format!("http://127.0.0.1:{}", self.port))
                && value("Content-Type").is_some_and(|kind| kind == "application/json");
            let mut text = String::new();
            let _ = request.as_reader().take(1000).read_to_string(&mut text);
            kind = "application/json";
            (status, body) = if !own {
                (403, json!({"message": "forbidden"}).to_string())
            } else {
                let decided = decide(db, &path, &text).and_then(|()| {
                    // After the answer about a paid order, the run goes on with the other carts.
                    let starts = matches!(path.as_str(), "/approve" | "/paid" | "/not-paid");
                    if starts && db.waits_for_fill()? {
                        (actions.fill)()
                    } else {
                        Ok(())
                    }
                });
                match decided {
                    Ok(()) => (200, "{}".into()),
                    Err(error) => (409, json!({"message": error.to_string()}).to_string()),
                }
            };
        } else if method == Method::Get && path == "/data" {
            kind = "application/json";
            (status, body) = match data(db) {
                Ok(data) => (200, data.to_string()),
                Err(error) => (500, json!({"message": error.to_string()}).to_string()),
            };
        } else if let Some(store) = path.strip_prefix("/cart/")
            && method == Method::Get
            && let Ok(store) = store.parse::<StoreId>()
        {
            // The address can open the cart of the user, so the data of the page does not have it.
            match (actions.link)(store) {
                Ok(url) => (status, body, location) = (303, String::new(), Some(url)),
                Err(error) => (status, body) = (409, error.to_string()),
            }
        } else if let Some((_, file_kind, file)) = FILES
            .iter()
            .find(|(name, ..)| method == Method::Get && *name == path)
        {
            (status, kind, body) = (200, file_kind, file.to_string());
        }
        let mut response = Response::from_string(body)
            .with_status_code(status)
            .with_header(header("Content-Type", kind))
            .with_header(header("Cache-Control", "no-store"))
            .with_header(header("X-Content-Type-Options", "nosniff"))
            .with_header(header("Referrer-Policy", "no-referrer"))
            .with_header(header(
                "Content-Security-Policy",
                "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src https: data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
            ));
        if let Some(url) = location {
            response.add_header(header("Location", &url));
        }
        let _ = request.respond(response);
        close
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{approval::FillState, placed::Placed, product::Product};
    use std::{
        io::Write,
        net::TcpStream,
        sync::atomic::{AtomicU32, Ordering},
        thread,
    };

    /// Runs the site and counts how often it starts to fill.
    fn run(site: &Site, db: &Db, fills: &AtomicU32) {
        let actions = Actions {
            fill: &|| {
                fills.fetch_add(1, Ordering::Relaxed);
                Ok(())
            },
            link: &|store| match store {
                StoreId::Treichel => Ok("https://store.example/?id=1#/cart".into()),
                _ => Err(Error::input("no cart yet")),
            },
        };
        site.run(db, &actions).unwrap();
    }

    fn ask(port: u16, method: &str, path: &str, host: &str, body: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(stream, "{method} {path} HTTP/1.1\r\nHost: {host}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        (answer[9..12].parse().unwrap(), answer)
    }

    #[test]
    fn serves_the_page_until_the_right_command_closes_it() {
        let db = Db::in_memory().unwrap();
        let site = Site::new("secret".into()).unwrap();
        let port = site.port();
        let local = format!("127.0.0.1:{port}");
        thread::scope(|scope| {
            let running = scope.spawn(|| run(&site, &db, &AtomicU32::new(0)));
            for path in ["/", "/app.js", "/style.css", "/data"] {
                assert_eq!(ask(port, "GET", path, &local, "").0, 200, "{path}");
            }
            assert!(ask(port, "GET", "/data", &local, "").1.contains("empty"));
            assert_eq!(ask(port, "GET", "/../Cargo.toml", &local, "").0, 404);
            assert_eq!(ask(port, "GET", "/data", "evil.example", "").0, 403);
            let (status, answer) = ask(port, "GET", "/cart/treichel", &local, "");
            assert_eq!(status, 303);
            assert!(answer.contains("Location: https://store.example/?id=1#/cart"));
            assert_eq!(ask(port, "GET", "/cart/peruzzo", &local, "").0, 409);
            assert_eq!(ask(port, "GET", "/cart/other", &local, "").0, 404);
            assert_eq!(
                ask(port, "GET", "/cart/treichel", "evil.example", "").0,
                403
            );
            assert_eq!(ask(port, "POST", "/close", &local, "guess").0, 403);
            assert_eq!(ask(port, "POST", "/close", &local, "secret").0, 200);
            running.join().unwrap();
        });
    }

    #[test]
    fn gives_the_cost_of_each_line_at_each_store() {
        let db = Db::in_memory().unwrap();
        let line = db.add_line("leite 1l", 6).unwrap();
        let milk = Product {
            price: Some(Money(489)),
            ..Product::new(StoreId::Nicolini, "1", "LEITE 1L", "")
        };
        db.choose(line, StoreId::Nicolini, Some(&milk), 6, None)
            .unwrap();
        db.choose(line, StoreId::Peruzzo, None, 1, None).unwrap();
        db.set_delivery(StoreId::Nicolini, &Default::default())
            .unwrap();
        let data = data(&db).unwrap();
        assert_eq!(
            data["costs"][line.to_string()],
            json!({"nicolini": 2934, "peruzzo": null})
        );
        assert_eq!(data["plans"][0]["total"], 2934);
        assert_eq!(data["names"]["nicolini"], "Nicolini");
    }

    #[test]
    fn takes_an_approval_only_from_its_own_page() {
        let db = Db::in_memory().unwrap();
        let line = db.add_line("leite 1l", 1).unwrap();
        let milk = Product {
            price: Some(Money(489)),
            ..Product::new(StoreId::Nicolini, "1", "LEITE 1L", "")
        };
        db.choose(line, StoreId::Nicolini, Some(&milk), 1, None)
            .unwrap();
        db.set_delivery(StoreId::Nicolini, &Default::default())
            .unwrap();
        let site = Site::new("secret".into()).unwrap();
        let port = site.port();
        let local = format!("127.0.0.1:{port}");
        let approve = |origin: &str, total: i64| {
            let headers = format!("{local}\r\nOrigin: {origin}\r\nContent-Type: application/json");
            ask(
                port,
                "POST",
                "/approve",
                &headers,
                &format!(r#"{{"stores":["nicolini"],"total":{total}}}"#),
            )
            .0
        };
        let fills = AtomicU32::new(0);
        thread::scope(|scope| {
            scope.spawn(|| run(&site, &db, &fills));
            assert_eq!(approve("https://evil.example", 489), 403);
            assert_eq!(ask(port, "POST", "/approve", &local, "{}").0, 403);
            assert_eq!(approve(&format!("http://{local}"), 1), 409);
            assert!(db.approved().unwrap().is_none());
            assert_eq!(fills.load(Ordering::Relaxed), 0);
            assert_eq!(approve(&format!("http://{local}"), 489), 200);
            assert_eq!(fills.load(Ordering::Relaxed), 1);
            assert!(db.approved().unwrap().is_some());

            // The cart lost its products, and the user did not pay.
            let answer = |path: &str| {
                let headers =
                    format!("{local}\r\nOrigin: http://{local}\r\nContent-Type: application/json");
                ask(port, "POST", path, &headers, r#"{"store":"nicolini"}"#).0
            };
            assert_eq!(answer("/paid"), 409);
            let placed = Placed {
                name: "LEITE".into(),
                before: 0,
                amount: 1000,
                lines: vec![(line, 1)],
            };
            db.place(StoreId::Nicolini, "1", &placed).unwrap();
            db.set_fill(StoreId::Nicolini, FillState::Gone, "Paid?")
                .unwrap();
            assert_eq!(answer("/not-paid"), 200);
            assert_eq!(fills.load(Ordering::Relaxed), 2);
            assert!(db.stores_with_placed().unwrap().is_empty());

            // The user paid the only order, so there is nothing left to fill.
            db.place(StoreId::Nicolini, "1", &placed).unwrap();
            assert_eq!(answer("/paid"), 200);
            assert_eq!(fills.load(Ordering::Relaxed), 2);
            assert!(db.lines().unwrap().is_empty());
            ask(port, "POST", "/close", &local, "secret");
        });
    }

    #[test]
    fn saves_a_fee_and_a_pick() {
        let db = Db::in_memory().unwrap();
        let line = db.add_line("leite 1l", 1).unwrap();
        decide(
            &db,
            "/delivery",
            r#"{"store":"guanabara-dom-pedro","fee":"12,90","arrives":"2099-12-31T18:00"}"#,
        )
        .unwrap();
        let saved = db.deliveries().unwrap()[&StoreId::GuanabaraDomPedro];
        assert_eq!((saved.fee, saved.minimum), (Money(1290), Money(5000)));
        assert_eq!(
            db.arrivals().unwrap()[&StoreId::GuanabaraDomPedro],
            "2099-12-31T18:00"
        );
        assert!(decide(&db, "/delivery", r#"{"store":"peruzzo","fee":"free"}"#).is_err());

        decide(
            &db,
            "/pick",
            &format!(r#"{{"line":{line},"store":"nicolini"}}"#),
        )
        .unwrap();
        assert_eq!(db.lines().unwrap()[0].pick, Some(StoreId::Nicolini));
        decide(&db, "/pick", &format!(r#"{{"line":{line},"store":null}}"#)).unwrap();
        assert_eq!(db.lines().unwrap()[0].pick, None);
        assert!(decide(&db, "/pick", r#"{"line":99,"store":null}"#).is_err());
    }

    #[test]
    fn changes_a_quantity_and_removes_a_line() {
        let db = Db::in_memory().unwrap();
        let line = db.add_line("leite 1l", 1).unwrap();
        let send = |path: &str, quantity: i64| {
            decide(
                &db,
                path,
                &json!({"line": line, "quantity": quantity}).to_string(),
            )
        };
        send("/quantity", 6).unwrap();
        assert!(send("/quantity", 0).is_err());
        assert!(send("/quantity", -1).is_err());
        assert_eq!(db.lines().unwrap()[0].quantity, 6);
        send("/remove", 0).unwrap();
        assert!(send("/remove", 0).is_err());
        assert!(db.lines().unwrap().is_empty());
    }

    #[test]
    fn a_club_member_gets_the_club_price() {
        let db = Db::in_memory().unwrap();
        let line = db.add_line("cerveja", 1).unwrap();
        let beer = Product {
            price: Some(Money(5999)),
            club_price: Some(Money(5748)),
            ..Product::new(StoreId::Nicolini, "1", "CERVEJA", "")
        };
        db.choose(line, StoreId::Nicolini, Some(&beer), 1, None)
            .unwrap();
        let cost = || data(&db).unwrap()["costs"][line.to_string()]["nicolini"].clone();
        assert_eq!(cost(), 5999);
        decide(&db, "/club", r#"{"store":"nicolini","member":true}"#).unwrap();
        assert_eq!(cost(), 5748);
        decide(&db, "/club", r#"{"store":"nicolini","member":false}"#).unwrap();
        assert_eq!(cost(), 5999);
    }

    #[test]
    fn everybody_gets_the_club_price_of_guanabara() {
        let db = Db::in_memory().unwrap();
        let line = db.add_line("achocolatado", 4).unwrap();
        let cocoa = Product {
            price: Some(Money(998)),
            club_price: Some(Money(898)),
            club_limit: Some(3),
            ..Product::new(StoreId::GuanabaraDomPedro, "1", "ACHOCOLATADO", "")
        };
        db.choose(line, StoreId::GuanabaraDomPedro, Some(&cocoa), 4, None)
            .unwrap();
        let data = data(&db).unwrap();
        assert_eq!(data["costs"][line.to_string()]["guanabara-dom-pedro"], 3692);
        assert_eq!(
            data["open_clubs"],
            json!(["guanabara-dom-pedro", "guanabara-d-almeida"])
        );
        // The page has no control for it, so the setting of the user stays empty.
        assert!(db.clubs().unwrap().is_empty());
    }
}
