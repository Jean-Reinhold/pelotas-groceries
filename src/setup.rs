//! Helps the user sign in to the stores that need an account.
//!
//! The user signs in on the page of the store, in the Chrome window of this tool. The tool never asks for a
//! password and never reads who is signed in. It only checks whether somebody is, and keeps the cookies of the store.

use crate::{
    browser::Browser,
    carts,
    error::Result,
    product::StoreId,
    session::Sessions,
    store::{peruzzo, stok},
};
use std::{
    io::{BufRead, Write},
    thread,
    time::{Duration, Instant},
};

pub struct Account {
    pub name: &'static str,
    /// The name in the file with the sign-ins.
    key: &'static str,
    url: &'static str,
    /// The page where a customer signs in or creates an account.
    login: &'static str,
    pub stores: &'static [StoreId],
    /// JavaScript that gives true only when somebody is signed in.
    check: &'static str,
    /// JavaScript that renews an old sign-in.
    renew: Option<&'static str>,
    /// The cookies that hold the sign-in.
    session: &'static [&'static str],
}

/// Nicolini fills a cart without an account.
pub const ACCOUNTS: [Account; 4] = [
    Account {
        name: "Treichel",
        key: carts::TREICHEL,
        url: "https://delivery.atacadotreichel.com.br/",
        login: "https://delivery.atacadotreichel.com.br/login",
        stores: &[StoreId::Treichel],
        // A visitor can fill a cart too. The cart of a customer has a profile, and the script does not read what is in it.
        check: "location.host === 'delivery.atacadotreichel.com.br' && fetch('/api/checkout/pub/orderForm')
            .then(answer => answer.json()).then(form => !!form.clientProfileData)",
        renew: None,
        // The number of the cart. Whoever has it can see the address of the customer.
        session: &["checkout.vtex.com"],
    },
    Account {
        name: "Guanabara",
        key: carts::GUANABARA,
        url: "https://smguanabaraonline.com.br/",
        login: "https://smguanabaraonline.com.br/",
        stores: &[StoreId::GuanabaraDomPedro, StoreId::GuanabaraDAlmeida],
        // The header has the cart in both cases, and "Entrar" only for a visitor.
        check: "(() => {
            const text = [...document.querySelectorAll('header')].map(header => header.innerText).join(' ')
            return /carrinho/i.test(text) && !/entrar/i.test(text)
        })()",
        renew: None,
        session: &["at", "rt"],
    },
    Account {
        name: "Peruzzo",
        key: carts::PERUZZO,
        url: "https://www.compreperuzzo.com.br/pelotas",
        login: "https://www.compreperuzzo.com.br/pelotas/conta/login",
        stores: &[StoreId::Peruzzo],
        // The page with the orders sends a visitor to the login page. The script does not read the page.
        check: "location.host === 'www.compreperuzzo.com.br' && fetch('/pelotas/conta/pedidos')
            .then(answer => answer.ok && !answer.url.includes('/conta/login'))",
        renew: Some(peruzzo::RENEW),
        session: &["token", "refreshToken", "session_http_only"],
    },
    Account {
        name: "Stok Center",
        key: carts::STOK,
        url: stok::HOST,
        login: "https://www.stokonline.com.br/login",
        stores: &[StoreId::StokCenter],
        check: stok::SIGNED_IN,
        renew: None,
        session: &["cliente-token", "vip-token", "sessao-id"],
    },
];

impl Account {
    /// Opens the store in Chrome and checks whether somebody is signed in there.
    pub fn is_signed_in(&self, browser: &mut Browser) -> Result<bool> {
        browser.go(self.url)?;
        browser.signed_in(self.check, self.renew)
    }

    /// Saves the cookies of the store from this Chrome, so that later commands need no browser.
    pub fn save(&self, browser: &mut Browser, sessions: &Sessions) -> Result<()> {
        sessions.save(self.key, &browser.cookies(self.url, self.session)?)
    }

    /// Shows the login page and waits until the user signed in there. Returns false when the time is over.
    pub fn wait_for_sign_in(&self, browser: &mut Browser, limit: Duration) -> Result<bool> {
        let deadline = Instant::now() + limit;
        browser.go(self.login)?;
        // The check runs beside the page, so it does not disturb the user who types there.
        while Instant::now() < deadline {
            if browser
                .wait_for(self.check, Duration::from_millis(100))?
                .is_some()
            {
                return Ok(true);
            }
            thread::sleep(Duration::from_secs(3));
        }
        Ok(false)
    }
}

/// Asks one question. None means that the user pressed only Enter, or closed the input.
pub fn ask(
    question: &str,
    input: &mut impl BufRead,
    output: &mut impl Write,
) -> Result<Option<String>> {
    write!(output, "{question} ")?;
    output.flush()?;
    let mut answer = String::new();
    input.read_line(&mut answer)?;
    Ok(Some(answer.trim().to_string()).filter(|answer| !answer.is_empty()))
}

/// Waits until the user signed in or skips the store. Returns whether somebody is signed in.
pub fn sign_in(
    name: &str,
    input: &mut impl BufRead,
    output: &mut impl Write,
    mut check: impl FnMut() -> Result<bool>,
) -> Result<bool> {
    if check()? {
        writeln!(output, "{name}: signed in.")?;
        return Ok(true);
    }
    writeln!(
        output,
        "{name}: sign in or create an account in the Chrome window."
    )?;
    loop {
        write!(output, "Press Enter when you are signed in, or type skip: ")?;
        output.flush()?;
        let mut answer = String::new();
        if input.read_line(&mut answer)? == 0 || answer.trim().eq_ignore_ascii_case("skip") {
            writeln!(output, "{name}: skipped.")?;
            return Ok(false);
        }
        if check()? {
            writeln!(output, "{name}: signed in.")?;
            return Ok(true);
        }
        writeln!(output, "{name}: nobody is signed in yet.")?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn try_sign_in(answers: &str, checks: &[bool]) -> (bool, usize, String) {
        let (mut output, mut done) = (Vec::new(), 0);
        let result = sign_in("Store", &mut answers.as_bytes(), &mut output, || {
            done += 1;
            Ok(checks[done - 1])
        });
        (result.unwrap(), done, String::from_utf8(output).unwrap())
    }

    #[test]
    fn asks_until_the_user_is_signed_in() {
        assert_eq!(
            try_sign_in("", &[true]),
            (true, 1, "Store: signed in.\n".into())
        );
        let (signed_in, checks, text) = try_sign_in("\n\n", &[false, false, true]);
        assert_eq!((signed_in, checks), (true, 3));
        assert!(text.contains("nobody is signed in yet"));
    }

    #[test]
    fn goes_on_without_an_account() {
        assert!(!try_sign_in("Skip\n", &[false]).0);
        // The user closed the terminal input.
        assert!(!try_sign_in("", &[false]).0);
    }

    #[test]
    fn an_empty_answer_changes_nothing() {
        let mut output = Vec::new();
        assert_eq!(
            ask("CEP?", &mut "\n".as_bytes(), &mut output).unwrap(),
            None
        );
        assert_eq!(
            ask("CEP?", &mut " 96010-300 \n".as_bytes(), &mut output)
                .unwrap()
                .as_deref(),
            Some("96010-300")
        );
    }

    #[test]
    fn every_account_names_its_own_stores() {
        let stores: Vec<StoreId> = ACCOUNTS
            .iter()
            .flat_map(|account| account.stores)
            .copied()
            .collect();
        assert_eq!(
            stores,
            [
                StoreId::Treichel,
                StoreId::GuanabaraDomPedro,
                StoreId::GuanabaraDAlmeida,
                StoreId::Peruzzo,
                StoreId::StokCenter
            ]
        );
    }
}
