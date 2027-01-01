//! Runs the real command against the fake stores. Every test has its own stores and its own data folder, so no test can
//! reach a real store or the sign-ins of the user.

mod stores;

use groceries::{
    db::Db,
    product::StoreId::{
        self, GbMix, GuanabaraDAlmeida, GuanabaraDomPedro, Nicolini, Peruzzo, StokCenter, Treichel,
    },
    setup::ACCOUNTS,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs, hint,
    io::{Read, Write},
    net::TcpStream,
    path::PathBuf,
    process::{self, Child, Command, Stdio},
    sync::atomic::{AtomicU32, Ordering},
    thread,
    time::{Duration, Instant},
};
use stores::{SECRET, Stores, products::product};

/// A normal list: the good, the line of the list, and its quantity.
const LIST: [(&str, &str, u32); 8] = [
    ("milk", "leite integral 1l", 12),
    ("rice", "arroz branco 5kg", 2),
    ("coffee", "café 500g", 2),
    ("beans", "feijão preto 1kg", 2),
    ("paper", "papel higiênico folha dupla 30m 12 rolos", 1),
    ("bananas", "banana prata 1kg", 2),
    ("water", "água com gás 500ml", 6),
    ("candy", "bala de goma 100g", 4),
];
const ALL_GOODS: [&str; 8] = [
    "milk", "rice", "coffee", "beans", "paper", "bananas", "water", "candy",
];

/// The goods to buy at each store.
type Orders<'a> = &'a [(StoreId, &'a [&'a str])];

/// A plan can have only one branch of Guanabara, so this is an order at every store that it can have.
const SIX_ORDERS: Orders = &[
    (Treichel, &["rice"]),
    (GuanabaraDomPedro, &["milk", "bananas"]),
    (GbMix, &["paper"]),
    (Nicolini, &["beans"]),
    (Peruzzo, &["coffee"]),
    (StokCenter, &["water", "candy"]),
];

fn stores_of(orders: Orders) -> Vec<StoreId> {
    orders.iter().map(|(store, _)| *store).collect()
}

/// Looks again and again until there is something, and fails after a while.
fn wait_for<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(Instant::now() < deadline, "waited too long for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

#[track_caller]
fn says(text: &str, part: &str) {
    assert!(text.contains(part), "\"{part}\" is not in:\n{text}");
}

fn read_json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

/// Sends a request to a program on this computer, as the browser of the user does. Gives the status, the headers and
/// the body. It never follows a redirect, because a link to a cart leads to the real store.
fn ask(address: &str, method: &str, path: &str, body: &str) -> (u16, String, String) {
    let host = address.trim_start_matches("http://");
    let mut stream = TcpStream::connect(host).unwrap();
    write!(
        stream,
        "{method} {path} HTTP/1.0\r\nHost: {host}\r\nOrigin: {address}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    (head[9..12].parse().unwrap(), head.into(), body.into())
}

/// What a command did.
struct Run {
    works: bool,
    out: String,
    err: String,
}

/// Waits for the end of a command. No command may show a cookie, the number of a cart or who the customer is.
fn finish(command: Child) -> Run {
    let output = command.wait_with_output().unwrap();
    let run = Run {
        works: output.status.success(),
        out: String::from_utf8(output.stdout).unwrap(),
        err: String::from_utf8(output.stderr).unwrap(),
    };
    for text in [&run.out, &run.err] {
        assert!(!text.contains(SECRET), "a command shows a secret: {text}");
    }
    run
}

/// Types the whole input of a command. Commands that read their input wait for the end of it.
fn type_in(command: &mut Child, text: &str) {
    let mut input = command.stdin.take().unwrap();
    input.write_all(text.as_bytes()).unwrap();
}

/// Somebody with own stores and an own data folder, which disappears at the end.
struct User {
    stores: Stores,
    folder: PathBuf,
}

impl User {
    fn new() -> User {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        User {
            stores: Stores::start(),
            folder: env::temp_dir().join(format!("groceries-cli-{}-{number}", process::id())),
        }
    }

    /// A user who signed in to these stores, and who has their catalogues and their fees.
    fn at(stores: &[StoreId]) -> User {
        let user = User::new();
        for account in &ACCOUNTS {
            if account.stores.iter().any(|store| stores.contains(store)) {
                user.sign_in(account.stores[0]);
            }
        }
        let names = stores.iter().map(|store| store.slug());
        user.ok(["sync"].into_iter().chain(names));
        if stores.contains(&Treichel) {
            user.ok(["address", "--cep", "96010-300"]);
        }
        if stores.contains(&Nicolini) {
            user.ok(["address", "--neighbourhood", "Centro"]);
        }
        user
    }

    /// A user who can buy everything everywhere, and enough for the smallest order of each store.
    fn with_everything() -> User {
        let user = User::at(&StoreId::ALL);
        user.list(&ALL_GOODS, &StoreId::ALL);
        let (rice, paper) = (user.line("rice"), user.line("paper"));
        user.ok(["set", &format!("{rice}:10"), &format!("{paper}:4")]);
        user
    }

    /// The environment has nothing that leads to the real folder or to a real store.
    fn start<'a>(&self, arguments: impl IntoIterator<Item = &'a str>) -> Child {
        Command::new(env!("CARGO_BIN_EXE_groceries"))
            .args(arguments)
            .env_clear()
            .env("XDG_DATA_HOME", &self.folder)
            .env("GROCERIES_STORES_URL", self.stores.address())
            // With this, the coverage counts what the command runs.
            .envs(env::var_os("LLVM_PROFILE_FILE").map(|file| ("LLVM_PROFILE_FILE", file)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn run<'a>(&self, arguments: impl IntoIterator<Item = &'a str>) -> Run {
        finish(self.start(arguments))
    }

    /// Runs a command that has to work, and gives what it prints.
    #[track_caller]
    fn ok<'a>(&self, arguments: impl IntoIterator<Item = &'a str>) -> String {
        let run = self.run(arguments);
        assert!(run.works, "{}", run.err);
        run.out
    }

    /// Runs a command that has to fail, and gives the reason.
    #[track_caller]
    fn fails<'a>(&self, arguments: impl IntoIterator<Item = &'a str>) -> String {
        let run = self.run(arguments);
        assert!(!run.works, "{}", run.out);
        run.err
    }

    fn login(&self, store: StoreId, cookies: &str) -> Run {
        let mut command = self.start(["login", store.slug(), "--cookie"]);
        type_in(&mut command, cookies);
        finish(command)
    }

    fn sign_in(&self, store: StoreId) {
        let run = self.login(store, &self.stores.cookies(store));
        assert!(run.works, "{}", run.err);
    }

    /// The file with the sign-ins.
    fn sessions(&self) -> PathBuf {
        self.folder.join("groceries/sessions.json")
    }

    /// What `status` says about a store.
    fn status(&self, store: StoreId) -> String {
        let status = self.ok(["status"]);
        let mut rows = status.lines();
        let row = rows.find(|row| row.starts_with(store.slug()));
        row.unwrap().to_string()
    }

    /// The number of the newest line for a good.
    fn line(&self, good: &str) -> String {
        let (_, name, _) = LIST.iter().find(|(known, ..)| *known == good).unwrap();
        let lines = read_json(&self.ok(["cart", "--json"]));
        let mut lines = lines.as_array().unwrap().iter();
        lines.rfind(|line| line["name"] == *name).unwrap()["id"].to_string()
    }

    /// Writes a line for a good, and gives its name and its quantity.
    fn add(&self, good: &str) -> (&'static str, u32) {
        let (_, name, quantity) = LIST.iter().find(|(known, ..)| *known == good).unwrap();
        self.ok(["add", &format!("{name}:{quantity}")]);
        (name, *quantity)
    }

    /// Writes a line for each of these goods, and chooses the right product at each of the stores.
    fn list(&self, goods: &[&str], stores: &[StoreId]) {
        for good in goods {
            let (name, quantity) = self.add(good);
            // Guanabara and GB Mix give a price only to a search.
            if stores.iter().any(|store| store.is_live()) {
                self.ok(["find", name]);
            }
            let choices = stores.iter().map(|store| {
                let (store, product) = (store.slug(), product(*store, good));
                let packs = i64::from(quantity) * 1000 / product.unit();
                match product.stock {
                    0 => format!("{store}:none"),
                    _ => format!("{store}:{}x{packs}", product.sku),
                }
            });
            let choices: Vec<String> = choices.collect();
            let line = self.line(good);
            let arguments = ["choose", &line].into_iter();
            self.ok(arguments.chain(choices.iter().map(String::as_str)));
        }
    }

    /// The cart on the website of a store: each good, and its quantity in units or kilograms.
    fn cart(&self, store: StoreId) -> BTreeMap<&'static str, f64> {
        let state = self.stores.state();
        let lines = state["carts"][store.slug()].as_array().unwrap().iter();
        let good = |line: &Value| {
            let mut goods = ALL_GOODS.into_iter();
            let is_it = |good: &&str| product(store, good).sku == line["sku"];
            goods.find(is_it).unwrap()
        };
        lines
            .map(|line| (good(line), line["quantity"].as_f64().unwrap()))
            .collect()
    }

    fn open_page(&self) -> Page<'_> {
        let process = self.start(["serve"]);
        let port = wait_for("the page", || {
            let text = fs::read_to_string(self.folder.join("groceries/site")).ok()?;
            text.split_once(' ')?.0.parse::<u16>().ok()
        });
        Page {
            user: self,
            process,
            address: format!("http://127.0.0.1:{port}"),
        }
    }
}

impl Drop for User {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// The comparison page in the browser of the user.
struct Page<'a> {
    user: &'a User,
    process: Child,
    address: String,
}

impl Drop for Page<'_> {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl Page<'_> {
    fn data(&self) -> Value {
        let (status, _, body) = ask(&self.address, "GET", "/data", "");
        assert_eq!(status, 200, "{body}");
        assert!(!body.contains(SECRET), "the page shows a secret: {body}");
        read_json(&body)
    }

    fn send(&self, path: &str, change: Value) {
        let (status, _, body) = ask(&self.address, "POST", path, &change.to_string());
        assert_eq!(status, 200, "{path}: {body}");
    }

    /// Buys each good at one store, whatever it costs.
    fn pick(&self, orders: Orders) {
        for (store, goods) in orders {
            for good in *goods {
                let line: i64 = self.user.line(good).parse().unwrap();
                self.send("/pick", json!({"line": line, "store": store}));
            }
        }
    }

    /// Clicks the button for the plan of these stores.
    fn click(&self, stores: &[StoreId]) {
        let total = plan(&self.data(), stores)["total"].clone();
        self.send("/approve", json!({"stores": stores, "total": total}));
    }

    /// Clicks the button, and gives what the page shows at the end of the fill.
    fn approve(&self, stores: &[StoreId]) -> Value {
        self.click(stores);
        wait_for("the end of the fill", || {
            let data = self.data();
            let is = |store: StoreId, state: &str| data["fills"][store.slug()]["state"] == state;
            let is_over = |store: &StoreId| is(*store, "done") || is(*store, "failed");
            // A question to the user, or an old cart that is not empty, ends the run before the first order.
            let stops = |store: &StoreId| {
                is(*store, "gone") || is(*store, "failed") && !stores.contains(store)
            };
            let ends = stores.iter().all(is_over) || StoreId::ALL.iter().any(stops);
            ends.then_some(data)
        })
    }
}

/// The plan with an order at exactly these stores.
#[track_caller]
fn plan<'a>(data: &'a Value, stores: &[StoreId]) -> &'a Value {
    let mut plans = data["plans"].as_array().unwrap().iter();
    let is_wanted = |plan: &&Value| {
        let orders = plan["orders"].as_array().unwrap().iter();
        orders
            .map(|order| order["store"].clone())
            .eq(stores.iter().map(|store| json!(store)))
    };
    plans.find(is_wanted).expect("the page shows this plan")
}

/// The lines of a cart in the order of their SKU: the SKU, the amount in thousandths of a unit or a kilogram, and the
/// price in centavos.
type Lines = Vec<(String, i64, i64)>;

fn line_of(sku: &Value, quantity: f64, total: &Value) -> (String, i64, i64) {
    let sku = sku.as_str().unwrap().to_string();
    let amount = (quantity * 1000.0).round() as i64;
    (sku, amount, total.as_i64().unwrap())
}

/// What a plan wants in the cart of a store.
fn ordered(data: &Value, stores: &[StoreId], store: StoreId) -> Lines {
    let orders = plan(data, stores)["orders"].as_array().unwrap().iter();
    let lines = orders
        .filter(|order| order["store"] == json!(store))
        .flat_map(|order| order["lines"].as_array().unwrap());
    let item = |ordered: &Value| {
        let mut list = data["lines"].as_array().unwrap().iter();
        let line = list.find(|line| line["id"] == ordered["line"]).unwrap();
        let product = &line["choices"][store.slug()]["product"];
        // Some stores count weighed goods in kilograms.
        let unit = match product["by_weight"] == true {
            true => product["content"]["micro"].as_f64().unwrap() / 1e6,
            false => 1.0,
        };
        let packs = ordered["packs"].as_f64().unwrap();
        line_of(&product["sku"], packs * unit, &ordered["total"])
    };
    let mut lines: Lines = lines.map(item).collect();
    lines.sort();
    lines
}

/// What the cart on the website of a store has.
fn held(user: &User, store: StoreId) -> Lines {
    let state = user.stores.state();
    let lines = state["carts"][store.slug()].as_array().unwrap().iter();
    let item = |line: &Value| {
        let quantity = line["quantity"].as_f64().unwrap();
        line_of(&line["sku"], quantity, &line["total"])
    };
    let mut lines: Lines = lines.map(item).collect();
    lines.sort();
    lines
}

#[test]
fn a_list_goes_from_seven_catalogues_into_the_cheapest_carts() {
    let user = User::new();
    for account in &ACCOUNTS {
        user.sign_in(account.stores[0]);
    }
    user.ok(["sync"]);
    user.ok(["address", "--cep", "96010-300", "--neighbourhood", "Centro"]);
    let status = user.ok(["status"]);
    let ready = status.lines().filter(|row| row.ends_with("  ready"));
    assert_eq!(ready.count(), StoreId::ALL.len(), "{status}");

    // The first hit is the right product, although a cheaper one looks like it.
    let names = LIST.map(|(_, name, _)| name);
    let found = read_json(&user.ok(["find", "--json"].into_iter().chain(names)));
    for (at, (good, ..)) in LIST.iter().enumerate() {
        for store in StoreId::ALL {
            let first = &found[at]["stores"][store.slug()][0]["sku"];
            assert_eq!(*first, product(store, good).sku, "{good} at {store}");
        }
    }
    user.list(
        &["milk", "rice", "coffee", "bananas", "candy"],
        &StoreId::ALL,
    );
    assert_eq!(user.ok(["refresh"]).matches("no price changed").count(), 7);
    says(&user.ok(["compare"]), "# Best plan: R$ 198.31");

    let page = user.open_page();
    let stores = [Nicolini, StokCenter];
    let data = page.approve(&stores);
    assert_eq!(data["plans"][0], *plan(&data, &stores));
    says(&user.ok(["fill", "--wait", "1"]), "Every cart is ready");
    for store in StoreId::ALL {
        assert_eq!(held(&user, store), ordered(&data, &stores, store));
    }
    assert_eq!(user.cart(Nicolini).len() + user.cart(StokCenter).len(), 5);

    for store in StoreId::ALL {
        let path = format!("/cart/{}", store.slug());
        let (status, head, _) = ask(&page.address, "GET", &path, "");
        assert_eq!(status, 303, "{store}");
        let mut lines = head.lines();
        let link = lines.find_map(|line| line.strip_prefix("Location: https://"));
        // A browser keeps the part behind the # for itself.
        let path = format!("/{}", link.unwrap().split('#').next().unwrap());
        let (status, _, shop) = ask(user.stores.address(), "GET", &path, "");
        assert_eq!(status, 200, "{store}");
        says(&shop, "Test shop");
        says(&shop, store.name());
        for good in user.cart(store).keys() {
            says(&shop, &product(store, good).name);
        }
    }
}

#[test]
fn every_cart_gets_its_products_and_loses_them_to_another_store() {
    let user = User::with_everything();
    let page = user.open_page();
    let (candy, others) = ALL_GOODS.split_last().unwrap();
    for orders in [
        SIX_ORDERS,
        &[(GuanabaraDAlmeida, others), (Nicolini, &[candy])],
        &[(Peruzzo, &ALL_GOODS)],
        &[(StokCenter, &ALL_GOODS)],
    ] {
        let stores = stores_of(orders);
        page.pick(orders);
        let data = page.approve(&stores);
        let filled = user.ok(["fill"]);
        // The carts cost what the page said, also for weighed goods, club prices and lower prices for several units.
        for surprise in ["price changed", "Delivery costs", "Check the delivery fee"] {
            assert!(!filled.contains(surprise), "{filled}");
        }
        for store in StoreId::ALL {
            assert_eq!(
                held(&user, store),
                ordered(&data, &stores, store),
                "{store}"
            );
        }
    }
}

#[test]
fn a_cookie_that_the_store_does_not_take_changes_nothing() {
    let user = User::new();
    for account in &ACCOUNTS {
        let store = account.stores[0];
        user.sign_in(store);
        let saved = fs::read_to_string(user.sessions()).unwrap();
        let right = user.stores.cookies(store);
        // Every value has the text that no command may show.
        assert!(right.split("; ").all(|cookie| cookie.contains(SECRET)));
        let wrong = right.replace(&format!("{SECRET}000"), &format!("{SECRET}fff"));
        for (cookies, reason) in [
            (wrong, "does not take this cookie"),
            (format!("other={SECRET}"), "there is no cookie of"),
        ] {
            let run = user.login(store, &cookies);
            assert!(!run.works);
            says(&run.err, reason);
            says(&run.err, account.name);
            let now = fs::read_to_string(user.sessions()).unwrap();
            assert_eq!(now, saved, "{store}");
        }
        says(&user.status(store), "  yes  ");
    }
}

#[test]
fn the_first_two_commands_can_create_the_database_at_the_same_time() {
    let user = User::new();
    let path = user.folder.join("groceries/groceries.db");
    for _ in 0..40 {
        // Every command opens the database like this. Two threads can do it closer together than two commands.
        let ready = AtomicU32::new(0);
        let open = || {
            ready.fetch_add(1, Ordering::SeqCst);
            while ready.load(Ordering::SeqCst) < 2 {
                hint::spin_loop();
            }
            Db::open(&path).err().map(|error| error.to_string())
        };
        thread::scope(|scope| {
            let commands = [(); 2].map(|()| scope.spawn(open));
            assert_eq!(
                commands.map(|command| command.join().unwrap()),
                [None, None]
            );
        });
        // The next round starts without a database again.
        fs::remove_dir_all(&user.folder).unwrap();
    }
}

#[test]
fn sign_ins_at_the_same_time_are_all_saved() {
    let user = User::new();
    // The first command creates the database.
    user.ok(["cart"]);
    let stores = ACCOUNTS.each_ref().map(|account| account.stores[0]);
    for _ in 0..10 {
        let mut commands = stores.map(|store| user.start(["login", store.slug(), "--cookie"]));
        for (command, store) in commands.iter_mut().zip(stores) {
            type_in(command, &user.stores.cookies(store));
        }
        for run in commands.map(finish) {
            assert!(run.works, "{}", run.err);
        }
        let status = user.ok(["status"]);
        // Nicolini has no accounts, and Guanabara has one for both branches.
        assert_eq!(status.matches("  yes  ").count(), 6, "{status}");
        // Without the file, nobody is signed in for the next round.
        fs::remove_file(user.sessions()).unwrap();
    }
}

#[test]
fn an_old_access_token_is_renewed_once_and_saved() {
    let user = User::at(&[GuanabaraDomPedro, Peruzzo]);
    for store in [GuanabaraDomPedro, Peruzzo] {
        let renewals = || {
            let requests = user.stores.requests(store).into_iter();
            let renews = |text: &String| {
                text.contains("refreshSession") || text.contains("/session/refresh")
            };
            requests.filter(renews).count()
        };
        assert_eq!(renewals(), 0);
        user.stores.expire(store);
        // The first command gets a new token, and the second one works with it.
        for _ in 0..2 {
            says(&user.status(store), "  yes  ");
            assert_eq!(renewals(), 1, "{store}");
        }
    }
}

#[test]
fn both_branches_of_guanabara_can_renew_their_sign_in_together() {
    let branches = [GuanabaraDomPedro, GuanabaraDAlmeida];
    let user = User::at(&branches);
    user.list(&["milk"], &branches);
    // The order of the requests differs from run to run.
    for _ in 0..10 {
        user.stores.expire(GuanabaraDomPedro);
        let run = user.run(["refresh"]);
        assert!(run.works && run.err.is_empty(), "{}", run.err);
    }
}

#[test]
fn a_store_that_refuses_is_not_asked_again() {
    let user = User::at(&[Nicolini, Peruzzo, StokCenter]);
    user.list(&["milk", "coffee"], &[Nicolini, Peruzzo, StokCenter]);
    user.stores.refuse(Nicolini);
    // The first page of the catalogue, and then the first product and the fee.
    for (arguments, requests, others) in [
        (
            &["sync", "nicolini", "peruzzo"][..],
            1,
            "Peruzzo: saved 11 products",
        ),
        (
            &["refresh"],
            2,
            "Peruzzo: no price changed\nStok Center: no price changed",
        ),
    ] {
        let before = user.stores.requests(Nicolini).len();
        let run = user.run(arguments.iter().copied());
        assert!(!run.works);
        says(
            &run.err,
            "Nicolini: pelotas.supernicolini.com.br refused the request with HTTP 403. Stopped",
        );
        says(&(run.out + &run.err), others);
        let asked = user.stores.requests(Nicolini).split_off(before);
        let different: BTreeSet<&String> = asked.iter().collect();
        assert_eq!(
            (asked.len(), different.len()),
            (requests, requests),
            "{asked:?}"
        );
    }
}

#[test]
fn a_store_that_refuses_does_not_stop_the_other_cart() {
    let user = User::at(&[Nicolini, StokCenter]);
    user.list(&["milk", "candy"], &[Nicolini, StokCenter]);
    let page = user.open_page();
    page.pick(&[(Nicolini, &["milk"]), (StokCenter, &["candy"])]);
    user.stores.refuse(Nicolini);
    let before = user.stores.requests(Nicolini).len();
    page.approve(&[Nicolini, StokCenter]);
    let reason = user.fails(["fill"]);
    says(
        &reason,
        "Nicolini: pelotas.supernicolini.com.br refused the request",
    );
    says(&reason, "1 of 2 carts are not ready");
    assert_eq!(user.stores.requests(Nicolini).len(), before + 1);
    assert_eq!(user.cart(StokCenter), [("candy", 4.0)].into());
}

#[test]
fn refresh_tells_what_changed_and_keeps_the_fee_of_the_user() {
    let user = User::at(&[Nicolini, StokCenter]);
    user.list(&["milk", "coffee"], &[Nicolini, StokCenter]);
    user.ok(["delivery", "stok-center", "5.00"]);
    let sku = |good| product(Nicolini, good).sku;
    user.stores.set_price(Nicolini, &sku("milk"), 459);
    user.stores.set_stock(Nicolini, &sku("coffee"), 0);
    user.stores.set_fee(Nicolini, 1299);
    user.stores.set_fee(StokCenter, 1990);
    assert_eq!(
        user.ok(["refresh"]),
        "Nicolini: LEITE LV SERRANA INTEGRAL 1L: R$ 4.39 -> R$ 4.59\n\
         Nicolini: CAFE PO DA PRACA TRAD 500G: R$ 35.90 -> not sold now\n\
         Nicolini: delivery: R$ 9.99 -> R$ 12.99\n\
         Stok Center: no price changed\n"
    );
    let compared = read_json(&user.ok(["compare", "--json"]));
    assert_eq!(compared["deliveries"]["nicolini"]["fee"], 1299);
    assert_eq!(compared["deliveries"]["stok-center"]["fee"], 500);
    let nothing = "Nicolini: no price changed\nStok Center: no price changed\n";
    assert_eq!(user.ok(["refresh"]), nothing);
}

#[test]
fn choose_takes_a_cheaper_lookalike_only_with_a_reason() {
    let user = User::at(&StoreId::ALL);
    for good in ["milk", "rice", "paper"] {
        user.add(good);
    }
    user.ok(["find", "leite 1l", "arroz 1kg", "papel higiênico"]);
    for (good, lookalike) in [
        ("milk", "skimmed"),
        ("rice", "small-rice"),
        ("paper", "thin-paper"),
    ] {
        let products = StoreId::ALL.map(|store| (store, product(store, lookalike)));
        let choice = |(store, product): &(StoreId, stores::Product)| {
            format!("{}:{}", store.slug(), product.sku)
        };
        let choices: Vec<String> = products.iter().map(choice).collect();
        let line = user.line(good);
        let arguments = ["choose", &line].into_iter();
        let reason = user.fails(arguments.chain(choices.iter().map(String::as_str)));
        says(&reason, "nothing changed");
        for (store, product) in products {
            says(
                &reason,
                &format!("{store}, {}: the line needs", product.name),
            );
        }
    }
    let lines = read_json(&user.ok(["cart", "--json"]));
    let mut lines = lines.as_array().unwrap().iter();
    assert!(lines.all(|line| line["choices"] == json!({})));

    let skimmed = format!("nicolini:{}", product(Nicolini, "skimmed").sku);
    let line = user.line("milk");
    user.ok(["choose", &line, &skimmed, "--accept", "The user likes it"]);
    let compared = user.ok(["compare"]);
    says(
        &compared,
        "LEITE LV SERRANA DESN 1L (differs: The user likes it)",
    );
}

#[test]
fn a_list_of_twelve_lines_is_compared_before_the_page_asks_again() {
    let user = User::at(&StoreId::ALL);
    user.list(&ALL_GOODS, &StoreId::ALL);
    user.list(&ALL_GOODS[..4], &StoreId::ALL);
    let mut command = user.start(["compare"]);
    // An open page asks every two seconds, and a fill compares several times.
    let deadline = Instant::now() + Duration::from_secs(2);
    while command.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            command.kill().unwrap();
            command.wait().unwrap();
            panic!("the comparison of 12 lines at 7 stores takes more than two seconds");
        }
        thread::sleep(Duration::from_millis(10));
    }
    says(&finish(command).out, "# Best plan: ");
}

#[test]
fn four_candies_cost_the_price_from_four_units() {
    let user = User::at(&[StokCenter]);
    user.list(&["candy"], &[StokCenter]);
    let compared = user.ok(["compare"]);
    says(
        &compared,
        "4 x  R$ 3.79  R$ 15.16  Bala De Goma Docinho 100g",
    );
    let page = user.open_page();
    let data = page.approve(&[StokCenter]);
    assert_eq!(
        data["plans"][0]["orders"][0]["lines"],
        json!([{"line": 1, "packs": 4, "price": 379, "total": 1516}])
    );
    assert_eq!(
        user.stores.state()["carts"]["stok-center"],
        json!([{"sku": "7008", "name": "Bala De Goma Docinho 100g", "quantity": 4, "total": 1516}])
    );
    assert!(!user.ok(["fill"]).contains("price changed"));
}

#[test]
fn two_lines_with_the_same_product_cost_what_the_cart_costs() {
    let user = User::at(&[StokCenter]);
    let candy = format!("stok-center:{}", product(StokCenter, "candy").sku);
    // The cart gets four units, so it has the price from four units.
    for line in ["1", "2"] {
        user.ok(["add", "bala de goma 100g:2"]);
        user.ok(["choose", line, &candy]);
    }
    let page = user.open_page();
    let data = page.approve(&[StokCenter]);
    let cart = &user.stores.state()["carts"]["stok-center"];
    assert_eq!(cart[0]["quantity"], 4);
    assert_eq!(data["plans"][0]["orders"][0]["items"], cart[0]["total"]);
}

#[test]
fn the_last_units_of_weighed_goods_are_for_sale() {
    let user = User::at(&[GuanabaraDomPedro]);
    // The store has 1.2 kg, and one unit in the cart is 0.1 kg.
    let sku = product(GuanabaraDomPedro, "bananas").sku;
    user.stores.set_stock(GuanabaraDomPedro, &sku, 12);
    let found = read_json(&user.ok(["find", "--json", "banana prata"]));
    let bananas = &found[0]["stores"]["guanabara-dom-pedro"][0];
    assert_eq!(
        (&bananas["sku"], &bananas["max_quantity"]),
        (&json!(sku), &json!(12))
    );
}

#[test]
fn a_cart_is_filled_after_the_approval_and_only_once() {
    let user = User::at(&[Nicolini, StokCenter]);
    user.list(&["milk", "candy"], &[Nicolini, StokCenter]);
    let requests = || user.stores.state()["requests"].clone();
    let before = requests();
    says(&user.fails(["fill"]), "the user approved no plan");
    assert_eq!(requests(), before);

    let page = user.open_page();
    page.pick(&[(Nicolini, &["milk"]), (StokCenter, &["candy"])]);
    let changes = user.stores.changes();
    // Nobody runs a command here. The page starts the fill.
    let data = page.approve(&[Nicolini, StokCenter]);
    assert_eq!(user.cart(Nicolini), [("milk", 12.0)].into());
    assert_eq!(user.cart(StokCenter), [("candy", 4.0)].into());
    assert_eq!(user.stores.changes(), changes + 2);
    let before = requests();
    let filled = user.ok(["fill"]);
    for store in ["nicolini", "stok-center"] {
        says(&filled, data["fills"][store]["message"].as_str().unwrap());
    }
    assert_eq!(user.ok(["fill"]), filled);
    assert_eq!(requests(), before);
}

#[test]
fn two_runs_at_once_change_a_cart_only_once() {
    let user = User::at(&[Nicolini, StokCenter]);
    user.list(&["milk", "rice", "water", "candy"], &[Nicolini, StokCenter]);
    let page = user.open_page();
    page.pick(&[
        (Nicolini, &["milk", "rice"]),
        (StokCenter, &["water", "candy"]),
    ]);
    let changes = user.stores.changes();
    let runs = [(); 2].map(|()| user.start(["fill", "--wait", "1"]));
    page.click(&[Nicolini, StokCenter]);
    let [first, second] = runs.map(finish);
    assert!(first.works && second.works, "{}{}", first.err, second.err);
    assert_eq!(first.out, second.out);
    assert_eq!(user.cart(Nicolini), [("milk", 12.0), ("rice", 2.0)].into());
    assert_eq!(
        user.cart(StokCenter),
        [("candy", 4.0), ("water", 6.0)].into()
    );
    assert_eq!(user.stores.changes(), changes + 4);
}

#[test]
fn a_new_plan_leaves_the_products_of_the_user_in_the_old_cart() {
    let user = User::at(&[Nicolini, StokCenter]);
    let put = |good, quantity| {
        let sku = product(StokCenter, good).sku;
        user.stores.put(StokCenter, &sku, quantity);
    };
    put("beans", 1);
    put("water", 1);
    user.list(&["milk", "water", "candy"], &[Nicolini, StokCenter]);
    let page = user.open_page();
    page.approve(&[StokCenter]);
    let expected = [
        ("beans", 1.0),
        ("milk", 12.0),
        ("water", 6.0),
        ("candy", 4.0),
    ];
    assert_eq!(user.cart(StokCenter), expected.into());

    // The user changes the candy on the website, so it is not a product of the tool any more.
    put("candy", 5);
    page.approve(&[Nicolini]);
    let expected = [("beans", 1.0), ("water", 1.0), ("candy", 5.0)];
    assert_eq!(user.cart(StokCenter), expected.into());
    let expected = [("milk", 12.0), ("water", 6.0), ("candy", 4.0)];
    assert_eq!(user.cart(Nicolini), expected.into());
    says(
        &user.ok(["fill"]),
        "Stok Center: 2 products of your last plan left it. The cart also has 2 products from before.",
    );
}

#[test]
fn a_payment_that_nobody_reported_stops_the_next_plan() {
    let user = User::at(&[Treichel, Nicolini]);
    user.list(&["rice", "milk"], &[Treichel, Nicolini]);
    user.ok(["set", &format!("{}:10", user.line("rice"))]);
    let page = user.open_page();
    page.pick(&[(Treichel, &["rice"]), (Nicolini, &["milk"])]);
    page.approve(&[Treichel, Nicolini]);
    // Treichel starts a cart with another number after an order.
    user.stores.pay(Treichel);
    let changes = user.stores.changes();

    page.pick(&[(Nicolini, &["rice"])]);
    page.approve(&[Nicolini]);
    let reason = user.fails(["fill"]);
    says(
        &reason,
        "Treichel: The products of the last fill are no longer in this cart. Did you pay for them?",
    );
    says(&reason, "groceries paid treichel");
    says(&reason, "groceries fill --again treichel");
    assert_eq!(user.stores.changes(), changes);
    assert_eq!(user.cart(Nicolini), [("milk", 12.0)].into());

    // The rice leaves the list, so the next plan has only the milk, which is in its cart already.
    let list = user.ok(["paid", "treichel"]);
    assert!(list.contains("leite") && !list.contains("arroz"), "{list}");
    page.approve(&[Nicolini]);
    user.ok(["fill"]);
    assert_eq!(user.stores.changes(), changes);
    assert_eq!(user.cart(Nicolini), [("milk", 12.0)].into());
}

#[test]
fn a_cart_that_the_user_emptied_can_be_filled_again() {
    let user = User::at(&[Nicolini, StokCenter]);
    user.list(&["milk", "candy"], &[Nicolini, StokCenter]);
    let page = user.open_page();
    page.pick(&[(Nicolini, &["milk"]), (StokCenter, &["candy"])]);
    page.approve(&[Nicolini, StokCenter]);
    user.stores.empty(StokCenter);
    page.approve(&[Nicolini, StokCenter]);
    says(&user.fails(["fill"]), "Did you pay for them?");
    assert_eq!(user.cart(StokCenter), [].into());
    let filled = user.ok(["fill", "--again", "stok-center"]);
    says(&filled, "Every cart is ready");
    assert_eq!(user.cart(StokCenter), [("candy", 4.0)].into());
    assert_eq!(user.cart(Nicolini), [("milk", 12.0)].into());
}

#[test]
fn a_store_with_too_few_units_gives_a_failed_cart() {
    let user = User::with_everything();
    let page = user.open_page();
    page.pick(SIX_ORDERS);
    // Somebody else bought most of it after the tool read the prices.
    for (store, goods) in SIX_ORDERS {
        let sku = product(*store, goods[0]).sku;
        user.stores.set_stock(*store, &sku, 1);
    }
    page.approve(&stores_of(SIX_ORDERS));
    let reason = user.fails(["fill"]);
    for (store, goods) in SIX_ORDERS {
        let mut lines = reason.lines();
        let line = lines.find(|line| line.starts_with(store.name())).unwrap();
        says(line, &product(*store, goods[0]).name);
    }
    says(&reason, "6 of 6 carts are not ready");
}

#[test]
fn status_goes_on_when_a_store_does_not_answer() {
    let user = User::at(&StoreId::ALL);
    for account in &ACCOUNTS {
        user.stores.silence(account.stores[0]);
        let run = user.run(["status"]);
        assert!(run.works);
        for row in run.out.lines().skip(1) {
            let store: StoreId = row.split(' ').next().unwrap().parse().unwrap();
            says(
                row,
                match store {
                    Nicolini => "  not needed  ",
                    _ if account.stores.contains(&store) => "  no answer  ",
                    _ => "  yes  ",
                },
            );
            assert!(row.ends_with("  ready"), "{row}");
        }
        says(&run.err, &format!("{}: no answer from ", account.name));
        assert_eq!(run.err.lines().count(), 1, "{}", run.err);
        user.stores.allow(account.stores[0]);
    }
}

#[test]
fn the_catalogue_of_nicolini_survives_a_broken_page() {
    let user = User::new();
    user.stores.break_page("/loja/page/2/");
    let run = user.run(["sync", "nicolini"]);
    assert!(run.works, "{}", run.err);
    says(&run.err, "page 2 is broken at the store");
    says(&run.err, "saved 6 products");
}

#[test]
fn guanabara_gets_no_query_for_more_than_ten_products() {
    let user = User::at(&[GuanabaraDomPedro]);
    let run = user.run(["find", "--limit", "12", "linha de costura"]);
    assert!(run.err.is_empty(), "{}", run.err);
    assert_eq!(run.out.matches("R$ 3.50").count(), 12, "{}", run.out);
}
