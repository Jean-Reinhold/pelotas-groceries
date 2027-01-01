//! Helps the user sign in to the stores that need an account.
//!
//! The user signs in on the page of the store. The tool never asks for a password and never reads who is signed in.
//! It keeps the cookies of the store, and only the API of the store tells whether they are a sign-in.

use crate::{
    carts,
    error::{Error, Result},
    product::StoreId,
    session::Cookies,
    store::osuper,
};
use std::io::{BufRead, Write};

pub struct Account {
    pub name: &'static str,
    /// The name in the file with the sign-ins.
    pub key: &'static str,
    /// The page where a customer signs in or creates an account. Chrome sends the cookies to this address.
    pub login: &'static str,
    pub stores: &'static [StoreId],
    /// The cookies that hold the sign-in.
    cookies: &'static [&'static str],
}

/// Nicolini fills a cart without an account.
pub const ACCOUNTS: [Account; 5] = [
    Account {
        name: "Treichel",
        key: carts::TREICHEL,
        login: "https://delivery.atacadotreichel.com.br/login",
        stores: &[StoreId::Treichel],
        // The number of the cart. Whoever has it can see the address of the customer.
        cookies: &["checkout.vtex.com"],
    },
    Account {
        name: "Guanabara",
        key: osuper::DOM_PEDRO.account,
        login: "https://smguanabaraonline.com.br/",
        stores: &[StoreId::GuanabaraDomPedro, StoreId::GuanabaraDAlmeida],
        cookies: &["at", "rt"],
    },
    Account {
        name: "GB Mix",
        key: osuper::GB_MIX.account,
        login: "https://gbmixonline.com.br/",
        stores: &[StoreId::GbMix],
        cookies: &["at", "rt"],
    },
    Account {
        name: "Peruzzo",
        key: carts::PERUZZO,
        login: "https://www.compreperuzzo.com.br/pelotas/conta/login",
        stores: &[StoreId::Peruzzo],
        cookies: &["token", "refreshToken", "session_http_only"],
    },
    Account {
        name: "Stok Center",
        key: carts::STOK,
        login: "https://www.stokonline.com.br/login",
        stores: &[StoreId::StokCenter],
        // The second one is for a visitor. Stok Center shows its prices with it.
        cookies: &["cliente-token", "vip-token", "sessao-id"],
    },
];

impl Account {
    /// The account that a store uses. None for a store without accounts.
    pub fn of(store: StoreId) -> Option<&'static Account> {
        ACCOUNTS
            .iter()
            .find(|account| account.stores.contains(&store))
    }

    /// Takes only the cookies that can hold a sign-in. The others say nothing about the user, or too much.
    pub fn select(&self, all: &Cookies) -> Result<Cookies> {
        let found: Cookies = self
            .cookies
            .iter()
            .filter_map(|name| Some((name.to_string(), all.get(*name)?.clone())))
            .collect();
        if found.is_empty() {
            return Err(Error::input(format!(
                "there is no cookie of {}. It needs {}",
                self.name,
                self.cookies.join(", ")
            )));
        }
        Ok(found)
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
    use crate::session::tests::cookies;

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
    fn keeps_only_the_cookies_of_the_sign_in() {
        let account = Account::of(StoreId::GuanabaraDAlmeida).unwrap();
        let all = cookies(&[("at", "1"), ("_ga", "tracking")]);
        assert_eq!(account.select(&all).unwrap(), cookies(&[("at", "1")]));
        let error = account.select(&cookies(&[("_ga", "tracking")]));
        let error = error.unwrap_err().to_string();
        assert!(
            error.contains("needs at, rt") && !error.contains("tracking"),
            "{error}"
        );
        assert!(Account::of(StoreId::Nicolini).is_none());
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
                StoreId::GbMix,
                StoreId::Peruzzo,
                StoreId::StokCenter
            ]
        );
    }
}
