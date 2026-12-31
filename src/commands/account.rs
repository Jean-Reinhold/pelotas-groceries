//! Where the user lives, the sign-ins, and what the stores charge for the delivery.

use super::{Tool, catalog::sync};
use groceries::{
    browser::Browser,
    carts::{self, OsuperCart, PeruzzoCart, StokCart},
    db::Db,
    delivery,
    error::{Error, Result},
    http::Client,
    money::Money,
    product::{Product, StoreId},
    session::{self, Cookies},
    setup::{self, Account},
    store::Platform,
    table::table,
};
use std::{
    env,
    io::{self, IsTerminal},
    thread,
    time::{Duration, Instant},
};

/// Opens a tab for a sign-in, in the Chrome window of this tool or in the Chrome at GROCERIES_CHROME_URL.
fn open_browser(tool: &Tool) -> Result<Browser> {
    match other_chrome() {
        Some(address) => Browser::attach(&address),
        None => Browser::open(&tool.folder.join("chrome")),
    }
}

/// A Chrome that is not the one of this tool, for example the user's own.
fn other_chrome() -> Option<String> {
    env::var("GROCERIES_CHROME_URL")
        .ok()
        .filter(|address| !address.is_empty())
}

/// One account of the user: its cookies, and what the API of the store says about them.
struct SignIn<'a> {
    tool: &'a Tool,
    http: Client,
    account: &'static Account,
}

impl SignIn<'_> {
    fn new<'a>(tool: &'a Tool, account: &'static Account) -> SignIn<'a> {
        SignIn {
            tool,
            http: tool.client(),
            account,
        }
    }

    /// Whether the store takes the saved cookies.
    fn works(&self) -> Result<bool> {
        carts::is_signed_in(&self.http, &self.tool.sessions, self.account.stores[0])
    }

    /// Saves the cookies and asks the store about them.
    fn take(&self, cookies: &Cookies) -> Result<bool> {
        let cookies = self.account.select(cookies)?;
        self.tool.sessions.save(self.account.key, &cookies)?;
        self.works()
    }

    /// Takes the cookies of this Chrome until the store accepts them, or until the time is over.
    fn wait(&self, browser: &mut Browser, limit: Duration) -> Result<bool> {
        let deadline = Instant::now() + limit;
        let mut seen = Cookies::new();
        loop {
            let cookies = browser.cookies(self.account.login)?;
            // Asks only after a cookie changed, so that a page that waits for the user does not load the store.
            if cookies != seen && self.account.select(&cookies).is_ok() && self.take(&cookies)? {
                return Ok(true);
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
            seen = cookies;
            thread::sleep(Duration::from_secs(2));
        }
    }

    /// Opens the login page only when no saved cookie and no cookie of this Chrome works.
    fn with_chrome(&self, wait: u64) -> Result<bool> {
        // Another Chrome can have a newer sign-in, so the user who names one always gets it.
        if other_chrome().is_none() && self.works()? {
            return Ok(true);
        }
        let mut browser = open_browser(self.tool)?;
        if self.wait(&mut browser, Duration::ZERO)? {
            return Ok(true);
        }
        println!(
            "Sign in to {} or create an account in the Chrome window. This command goes on by itself.",
            self.account.name
        );
        browser.go(self.account.login)?;
        self.wait(&mut browser, Duration::from_secs(wait * 60))
    }
}

/// A product that the store can sell now, to ask for the delivery fee.
fn sample(db: &Db, store: StoreId) -> Result<Product> {
    let products = db.catalog(store)?;
    let best = products
        .into_iter()
        .max_by_key(|p| p.max_quantity.unwrap_or(u32::MAX));
    best.ok_or_else(|| {
        Error::input(format!(
            "no catalogue for {store}. Run: groceries sync {}",
            store.slug()
        ))
    })
}

pub fn address(tool: &Tool, cep: Option<String>, neighbourhood: Option<String>) -> Result<()> {
    let db = &tool.db;
    if let Some(cep) = cep {
        db.set_cep(&cep)?;
    }
    if let Some(name) = neighbourhood {
        db.set_neighbourhood(&name)?;
    }
    let http = tool.client();
    let mut fees = Vec::new();
    if let Some(cep) = db.cep()? {
        let answer = sample(db, StoreId::Treichel)
            .and_then(|p| delivery::treichel(&http, &cep, &[(&p.sku, 1)]));
        fees.push((StoreId::Treichel, answer));
    }
    if let Some(name) = db.neighbourhood()? {
        let answer =
            sample(db, StoreId::Nicolini).and_then(|p| delivery::nicolini(&http, &name, &p.sku));
        fees.push((StoreId::Nicolini, answer.map(|fee| (fee, None))));
    }
    for (store, answer) in fees {
        match answer {
            Ok((fee, arrives)) => {
                db.set_delivery(store, &fee)?;
                if let Some(arrives) = arrives {
                    db.set_arrival(store, &arrives)?;
                }
            }
            Err(error) => eprintln!("{store}: {error}"),
        }
    }
    show_deliveries(db)
}

pub fn show_deliveries(db: &Db) -> Result<()> {
    let known = db.deliveries()?;
    let arrivals = db.arrivals()?;
    let mut rows = vec![
        ["STORE", "FEE", "MINIMUM", "FREE FROM", "ARRIVES BY"]
            .map(String::from)
            .to_vec(),
    ];
    for store in StoreId::ALL {
        let rule = known
            .get(&store)
            .copied()
            .unwrap_or_else(|| delivery::published(store));
        let fee = if known.contains_key(&store) {
            rule.fee.to_string()
        } else {
            "unknown".into()
        };
        let minimum = if rule.minimum > Money::ZERO {
            rule.minimum.to_string()
        } else {
            "-".into()
        };
        rows.push(vec![
            store.slug().into(),
            fee,
            minimum,
            rule.free_from.map_or("-".into(), |m| m.to_string()),
            arrivals
                .get(&store)
                .map_or("unknown".into(), |time| time.replace("T", " ")),
        ]);
    }
    print!("{}", table(&rows));
    Ok(())
}

pub fn run_setup(tool: &Tool, check: bool) -> Result<()> {
    let db = &tool.db;
    if check {
        for account in &setup::ACCOUNTS {
            let state = if SignIn::new(tool, account).works()? {
                "signed in"
            } else {
                "not signed in"
            };
            println!("{}: {state}", account.name);
        }
        return Ok(());
    }
    if !io::stdin().is_terminal() {
        return Err(Error::input(
            "setup asks questions. Run it in your own terminal: groceries setup",
        ));
    }
    let (mut input, mut output) = (io::stdin().lock(), io::stdout());
    println!(
        "Your answers and your sign-in stay on this computer, in {}.\n",
        tool.folder.display()
    );
    let known = |value: Option<String>| value.map_or(String::new(), |value| format!(" [{value}]"));
    if let Some(cep) = setup::ask(
        &format!("Postal code (CEP){}:", known(db.cep()?)),
        &mut input,
        &mut output,
    )? {
        db.set_cep(&cep)?;
    }
    let question = format!("Neighbourhood{}:", known(db.neighbourhood()?));
    if let Some(name) = setup::ask(&question, &mut input, &mut output)? {
        db.set_neighbourhood(&name)?;
    }
    println!();
    let mut browser: Option<Browser> = None;
    for account in &setup::ACCOUNTS {
        let sign_in = SignIn::new(tool, account);
        let mut page_is_open = false;
        let signed_in = setup::sign_in(account.name, &mut input, &mut output, || {
            if !page_is_open && sign_in.works()? {
                return Ok(true);
            }
            let browser = match &mut browser {
                Some(browser) => browser,
                None => browser.insert(open_browser(tool)?),
            };
            if sign_in.wait(browser, Duration::ZERO)? {
                return Ok(true);
            }
            if !page_is_open {
                browser.go(account.login)?;
                page_is_open = true;
            }
            Ok(false)
        })?;
        if signed_in {
            // The rest of the setup works without this fee.
            if let Err(error) = read_account(tool, account.stores) {
                eprintln!("{}: {error}", account.name);
            }
        } else if let Some(browser) = &mut browser {
            // The cookies of a visitor are useful too: Stok Center shows its prices with them.
            sign_in.wait(browser, Duration::ZERO)?;
        }
    }
    drop(browser);
    println!();
    sync(tool, Vec::new())?;
    address(tool, None, None)
}

pub fn login(tool: &Tool, store: StoreId, wait: u64, cookie: bool) -> Result<()> {
    let Some(account) = Account::of(store) else {
        println!("{store} needs no account.");
        return Ok(());
    };
    let old = tool.sessions.get(account.key)?;
    let sign_in = SignIn::new(tool, account);
    let result = if cookie {
        // Not an argument, because every program can read the arguments of another one.
        io::read_to_string(io::stdin())
            .map_err(Error::from)
            .and_then(|text| sign_in.take(&session::parse(&text)))
    } else {
        sign_in.with_chrome(wait)
    };
    if !matches!(result, Ok(true)) && !old.is_empty() {
        // What was there before can still work.
        tool.sessions.save(account.key, &old)?;
    }
    if !result? {
        return Err(Error::input(if cookie {
            format!(
                "{} does not take this cookie. Copy it again from a browser where you are signed in",
                account.name
            )
        } else {
            format!("nobody signed in to {} in {wait} minutes", account.name)
        }));
    }
    println!(
        "{}: signed in. The next commands need no browser.",
        account.name
    );
    read_account(tool, account.stores)
}

/// Saves what only the account of the user shows: the fee for its address, and the club prices.
fn read_account(tool: &Tool, stores: &[StoreId]) -> Result<()> {
    let (db, http, sessions) = (&tool.db, tool.client(), &tool.sessions);
    for &store in stores {
        let (delivery, arrives) = match store.platform() {
            Platform::Mercafacil => (PeruzzoCart::open(&http, sessions)?.delivery(None)?, None),
            Platform::VipCommerce => StokCart::open(&http, sessions)?.delivery(1)?,
            // Their fees depend on the area in the settings, and not on an account.
            Platform::Vtex | Platform::WooCommerce => continue,
            Platform::Osuper(shop) => OsuperCart::open(&http, sessions, shop)?.delivery()?,
        };
        db.set_delivery(store, &delivery)?;
        // An old time is worse than none, so this also clears it.
        db.set_arrival(store, arrives.as_deref().unwrap_or_default())?;
        if !store.club_is_open() {
            // Peruzzo and Stok Center give the club price to every customer who is signed in.
            let mut clubs = db.clubs()?;
            clubs.insert(store);
            db.set_clubs(&clubs)?;
        }
        let from = match delivery.minimum {
            Money::ZERO => String::new(),
            minimum => format!(", for orders from {minimum}"),
        };
        println!(
            "{store}: delivery to the address of your account costs {}{from}.",
            delivery.fee
        );
    }
    Ok(())
}
