//! The sign-ins of the stores, so that requests need no browser.
//!
//! A sign-in is as good as a password. The file is readable only by the user, and no message shows a value from it.

use crate::{
    error::{Error, Result},
    http::Response,
};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{ErrorKind, Write},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
};

/// The cookies of one store that hold the sign-in.
pub type Cookies = BTreeMap<String, String>;

pub struct Sessions {
    file: PathBuf,
}

impl Sessions {
    pub fn new(file: PathBuf) -> Sessions {
        Sessions { file }
    }

    /// Waits until no other thread and no other command has this lock. It ends when the file goes out of scope.
    fn lock(&self, name: &str) -> Result<File> {
        let lock = File::create(self.file.with_extension(name))?;
        lock.lock()?;
        Ok(lock)
    }

    /// The turn to renew the sign-in of an account. A store takes each refresh token only once, so whoever waited here
    /// has to read the sign-in again.
    pub fn renewal(&self, account: &str) -> Result<File> {
        self.lock(&format!("{account}.lock"))
    }

    fn all(&self) -> Result<BTreeMap<String, Cookies>> {
        let text = match fs::read_to_string(&self.file) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(error) => return Err(error.into()),
        };
        serde_json::from_str(&text).map_err(|_| {
            Error::data(format!(
                "cannot read the sign-ins in {}. Delete the file and sign in again",
                self.file.display()
            ))
        })
    }

    /// Empty when there is no sign-in.
    pub fn get(&self, account: &str) -> Result<Cookies> {
        Ok(self.all()?.remove(account).unwrap_or_default())
    }

    pub fn save(&self, account: &str, cookies: &Cookies) -> Result<()> {
        // A change reads the whole file and writes it again.
        let _change = self.lock("lock")?;
        let mut all = self.all()?;
        all.insert(account.to_string(), cookies.clone());
        let text = serde_json::to_string(&all).map_err(|e| Error::data(e.to_string()))?;
        // A reader sees the old file or the new one, and never a half.
        let new = self
            .file
            .with_extension(format!("{}.new", std::process::id()));
        let _ = fs::remove_file(&new);
        File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&new)?
            .write_all(text.as_bytes())?;
        Ok(fs::rename(&new, &self.file)?)
    }
}

/// Reads the text of a `Cookie` header, with or without its name: "at=1; rt=2".
pub fn parse(text: &str) -> Cookies {
    let text = text.trim();
    let start = text.get(..7).filter(|s| s.eq_ignore_ascii_case("cookie:"));
    text[start.map_or(0, str::len)..]
        .split(';')
        .filter_map(|pair| pair.trim().split_once('='))
        .map(|(name, value)| (name.trim().to_string(), value.trim().to_string()))
        .collect()
}

/// The value of the `Cookie` header.
pub fn header(cookies: &Cookies) -> String {
    let pairs: Vec<String> = cookies
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    pairs.join("; ")
}

/// Takes the new values that a store sends for cookies that this tool knows.
pub fn renew(cookies: &mut Cookies, response: &Response) {
    for (name, text) in &response.headers {
        if !name.eq_ignore_ascii_case("set-cookie") {
            continue;
        }
        let pair = text.split(';').next().unwrap_or_default();
        if let Some((name, value)) = pair.split_once('=')
            && !value.is_empty()
            && let Some(known) = cookies.get_mut(name.trim())
        {
            *known = value.to_string();
        }
    }
}

/// Turns `%7B` back into `{`.
pub fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let code = (bytes[i] == b'%')
            .then(|| text.get(i + 1..i + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        decoded.push(code.unwrap_or(bytes[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::{
        os::unix::fs::PermissionsExt,
        sync::atomic::{AtomicU32, Ordering},
    };

    pub fn cookies(pairs: &[(&str, &str)]) -> Cookies {
        pairs
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect()
    }

    /// Sign-ins in a new folder that disappears after the test.
    pub struct Temporary(pub Sessions);

    impl Temporary {
        pub fn create() -> Temporary {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let name = format!(
                "groceries-sessions-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let folder = std::env::temp_dir().join(name);
            fs::create_dir_all(&folder).unwrap();
            Temporary(Sessions::new(folder.join("sessions.json")))
        }
    }

    impl Drop for Temporary {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(self.0.file.parent().unwrap());
        }
    }

    #[test]
    fn keeps_each_store_in_a_private_file() {
        let sessions = Temporary::create();
        assert!(sessions.0.get("a").unwrap().is_empty());
        sessions.0.save("a", &cookies(&[("t", "1")])).unwrap();
        sessions.0.save("b", &cookies(&[("t", "2")])).unwrap();
        sessions.0.save("a", &cookies(&[("t", "3")])).unwrap();
        assert_eq!(sessions.0.get("a").unwrap()["t"], "3");
        assert_eq!(sessions.0.get("b").unwrap()["t"], "2");
        let mode = fs::metadata(&sessions.0.file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_broken_file_does_not_show_its_content() {
        let sessions = Temporary::create();
        fs::write(&sessions.0.file, r#"{"a":{"t":"secret""#).unwrap();
        let error = sessions.0.get("a").unwrap_err().to_string();
        assert!(!error.contains("secret"), "{error}");
        assert!(sessions.0.save("a", &Cookies::new()).is_err());
    }

    #[test]
    fn takes_new_values_only_for_known_cookies() {
        let mut known = cookies(&[("token", "old"), ("refresh", "same")]);
        let response = Response {
            status: 200,
            headers: [
                "token=new==; Path=/; HttpOnly",
                "refresh=; Max-Age=0",
                "ads=1",
            ]
            .map(|text| ("Set-Cookie".into(), text.into()))
            .to_vec(),
            body: String::new(),
        };
        renew(&mut known, &response);
        assert_eq!(header(&known), "refresh=same; token=new==");
    }

    #[test]
    fn reads_the_text_of_a_cookie_header() {
        let expected = cookies(&[("at", "e30="), ("cart", "__ofid=0a")]);
        for text in [
            "at=e30=; cart=__ofid=0a",
            "Cookie: at=e30=;cart=__ofid=0a\n",
            "cookie:at=e30= ; cart = __ofid=0a; flag",
        ] {
            assert_eq!(parse(text), expected, "{text}");
        }
        assert_eq!(parse(" ã é "), Cookies::new());
    }

    #[test]
    fn decodes_a_cookie() {
        assert_eq!(decode("%7B%22a%22%3A1%7D"), r#"{"a":1}"#);
        assert_eq!(decode("50% ã %C3%A3 %"), "50% ã ã %");
    }
}
