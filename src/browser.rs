//! Drives a visible Chrome window, where the user signs in on the page of a store. Nothing else needs a browser.
//!
//! The window uses its own profile, apart from the user's Chrome. It does not hide that a program controls it.

use crate::error::{Error, Result};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    net::TcpStream,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket, stream::MaybeTlsStream};

pub struct Browser {
    socket: WebSocket<MaybeTlsStream<TcpStream>>,
    last_id: u64,
    process: Option<Child>,
    /// The tab in a Chrome that serves several tabs over one connection.
    session: Option<String>,
}

fn failed(what: &str, reason: impl ToString) -> Error {
    Error::Network {
        host: "Chrome".into(),
        reason: format!("{what}: {}", reason.to_string()),
    }
}

fn find_chrome() -> Result<PathBuf> {
    const NAMES: [&str; 7] = [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/usr/bin/google-chrome",
        "/usr/bin/google-chrome-stable",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
        "/snap/bin/chromium",
    ];
    std::env::var_os("GROCERIES_CHROME")
        .map(PathBuf::from)
        .or_else(|| NAMES.iter().map(PathBuf::from).find(|path| path.exists()))
        .ok_or_else(|| {
            Error::input(
                "a sign-in needs Google Chrome. Install it, or set GROCERIES_CHROME to its path",
            )
        })
}

/// Finds an open tab, or asks Chrome for a new one. Returns the address to control it.
/// The profile folder has the port of the window that uses it.
fn find_tab(profile: &Path) -> Option<String> {
    let port: u16 = fs::read_to_string(profile.join("DevToolsActivePort"))
        .ok()?
        .lines()
        .next()?
        .parse()
        .ok()?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(3)))
        .build()
        .into();
    let text = agent
        .get(format!("http://127.0.0.1:{port}/json"))
        .call()
        .ok()?
        .body_mut()
        .read_to_string()
        .ok()?;
    let tabs: Vec<Value> = serde_json::from_str(&text).ok()?;
    if let Some(address) = tabs
        .iter()
        .find(|tab| tab["type"] == "page" && tab["url"] == "about:blank")
        .and_then(|tab| tab["webSocketDebuggerUrl"].as_str())
    {
        return Some(address.to_string());
    }
    let new = agent
        .put(format!("http://127.0.0.1:{port}/json/new?about:blank"))
        .send_empty()
        .ok()?
        .body_mut()
        .read_to_string()
        .ok()?;
    let tab: Value = serde_json::from_str(&new).ok()?;
    Some(tab["webSocketDebuggerUrl"].as_str()?.to_string())
}

impl Browser {
    /// Opens a tab in the window of this profile. Starts Chrome when the window is not open.
    pub fn open(profile: &Path) -> Result<Browser> {
        fs::create_dir_all(profile)?;
        let (address, process) = match find_tab(profile) {
            Some(address) => (address, None),
            None => {
                let _ = fs::remove_file(profile.join("DevToolsActivePort"));
                let mut process = Command::new(find_chrome()?)
                    .arg(format!("--user-data-dir={}", profile.display()))
                    .args([
                        "--remote-debugging-port=0",
                        "--no-first-run",
                        "--no-default-browser-check",
                        "about:blank",
                    ])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .map_err(|e| failed("cannot start", e))?;
                let deadline = Instant::now() + Duration::from_secs(20);
                loop {
                    if let Some(address) = find_tab(profile) {
                        break (address, Some(process));
                    }
                    if Instant::now() > deadline {
                        let _ = process.kill();
                        let _ = process.wait();
                        return Err(failed("cannot start", "no answer after 20 seconds"));
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
        };
        let (socket, _) = tungstenite::connect(address).map_err(|e| failed("cannot connect", e))?;
        Browser::start(socket, process).prepare()
    }

    /// Opens a tab in a Chrome that is already open for programs, for example the user's own Chrome with the omp
    /// extension. The user is signed in to the stores there. The address must be on this computer.
    pub fn attach(address: &str) -> Result<Browser> {
        let address = address.trim_end_matches('/');
        let local = ["http://127.0.0.1:", "http://localhost:"];
        if !local.iter().any(|start| {
            address
                .strip_prefix(start)
                .is_some_and(|port| port.parse::<u16>().is_ok())
        }) {
            return Err(Error::input(
                "GROCERIES_CHROME_URL must look like http://127.0.0.1:9222",
            ));
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(5)))
            .build()
            .into();
        let version: Value = agent
            .get(format!("{address}/json/version"))
            .call()
            .and_then(|mut answer| answer.body_mut().read_to_string())
            .map_err(|e| failed("cannot connect", e))
            .and_then(|text| {
                serde_json::from_str(&text).map_err(|e| failed("sent unexpected data", e))
            })?;
        let socket = version["webSocketDebuggerUrl"]
            .as_str()
            .ok_or_else(|| failed("cannot connect", "no address for programs"))?;
        let (socket, _) = tungstenite::connect(socket).map_err(|e| failed("cannot connect", e))?;
        let mut browser = Browser::start(socket, None);
        // Always a new tab. The other tabs belong to the user.
        let tab = browser.call("Target.createTarget", json!({"url": "about:blank"}))?;
        let session = browser.call(
            "Target.attachToTarget",
            json!({"targetId": tab["targetId"], "flatten": true}),
        )?;
        browser.session = Some(
            session["sessionId"]
                .as_str()
                .ok_or_else(|| failed("cannot open a tab", "no session"))?
                .to_string(),
        );
        browser.prepare()
    }

    fn start(socket: WebSocket<MaybeTlsStream<TcpStream>>, process: Option<Child>) -> Browser {
        Browser {
            socket,
            last_id: 0,
            process,
            session: None,
        }
    }

    fn prepare(self) -> Result<Browser> {
        let mut browser = self;
        browser.call("Page.enable", json!({}))?;
        // Chrome ignores mouse clicks in a tab that another tab covers.
        browser.call("Page.bringToFront", json!({}))?;
        Ok(browser)
    }

    /// Reads the next message. None means that the time is over.
    fn read(&mut self, deadline: Instant) -> Result<Option<Value>> {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(None);
        }
        if let MaybeTlsStream::Plain(stream) = self.socket.get_ref() {
            stream.set_read_timeout(Some(left))?;
        }
        match self.socket.read() {
            Ok(Message::Text(text)) => serde_json::from_str(&text)
                .map(Some)
                .map_err(|e| failed("sent unexpected data", e)),
            Ok(_) => Ok(Some(Value::Null)),
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                Ok(None)
            }
            Err(e) => Err(failed("closed the connection", e)),
        }
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.last_id += 1;
        let mut message = json!({"id": self.last_id, "method": method, "params": params});
        if let Some(session) = &self.session {
            message["sessionId"] = json!(session);
        }
        self.socket
            .send(Message::text(message.to_string()))
            .map_err(|e| failed(method, e))?;
        let deadline = Instant::now() + Duration::from_secs(30);
        while let Some(mut message) = self.read(deadline)? {
            if message["id"] == self.last_id {
                if let Some(error) = message["error"]["message"].as_str() {
                    return Err(failed(method, error));
                }
                return Ok(message["result"].take());
            }
        }
        Err(failed(method, "no answer after 30 seconds"))
    }

    /// Runs JavaScript in the page and returns its value. Waits for a promise.
    pub fn run(&mut self, script: &str) -> Result<Value> {
        let mut answer = self.call(
            "Runtime.evaluate",
            json!({"expression": script, "awaitPromise": true, "returnByValue": true}),
        )?;
        if let Some(error) = answer.get("exceptionDetails") {
            let text = error["exception"]["description"]
                .as_str()
                .unwrap_or("the page script failed");
            return Err(failed("page", text.lines().next().unwrap_or_default()));
        }
        Ok(answer["result"]["value"].take())
    }

    /// The cookies with these names that Chrome sends to the address. They can be a sign-in, so never print them.
    pub fn cookies(&mut self, url: &str, names: &[&str]) -> Result<BTreeMap<String, String>> {
        let answer = self.call("Network.getCookies", json!({"urls": [url]}))?;
        Ok(answer["cookies"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|cookie| Some((cookie["name"].as_str()?, cookie["value"].as_str()?)))
            .filter(|(name, _)| names.contains(name))
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect())
    }

    pub fn go(&mut self, url: &str) -> Result<()> {
        let answer = self.call("Page.navigate", json!({"url": url}))?;
        match answer["errorText"].as_str() {
            Some(error) => Err(failed("cannot open the page", error)),
            None => Ok(()),
        }
    }

    /// Waits until the script gives a value other than null, false or an empty string.
    pub fn wait_for(&mut self, script: &str, limit: Duration) -> Result<Option<Value>> {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            match self.run(script) {
                Ok(Value::Null | Value::Bool(false)) => {}
                Ok(Value::String(text)) if text.is_empty() => {}
                Ok(value) => return Ok(Some(value)),
                // The page can change while the script runs.
                Err(Error::Network { reason, .. })
                    if reason.contains("context") || reason.contains("navigated") => {}
                Err(error) => return Err(error),
            }
            thread::sleep(Duration::from_millis(200));
        }
        Ok(None)
    }

    /// Checks whether somebody is signed in to the store of this page. CHECK gives true for a customer.
    /// When it fails, runs RENEW once, which asks the store to renew an old sign-in.
    pub fn signed_in(&mut self, check: &str, renew: Option<&str>) -> Result<bool> {
        if let Some(renew) = renew {
            if self.wait_for(check, Duration::from_secs(3))?.is_some() {
                return Ok(true);
            }
            self.run(renew)?;
        }
        Ok(self.wait_for(check, Duration::from_secs(10))?.is_some())
    }
}

impl Drop for Browser {
    /// Closes the window that this tool started. In a window that was open before, closes only the tab.
    fn drop(&mut self) {
        let Some(mut process) = self.process.take() else {
            let _ = self.call("Page.close", json!({}));
            return;
        };
        // A clean exit lets Chrome save the cookies.
        let _ = self.call("Browser.close", json!({}));
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if matches!(process.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let _ = process.kill();
        let _ = process.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run with: cargo test browser -- --ignored
    #[test]
    #[ignore = "opens a Chrome window"]
    fn runs_a_script_and_reads_an_answer() {
        let profile = std::env::temp_dir().join(format!("groceries-chrome-{}", std::process::id()));
        let mut browser = Browser::open(&profile).unwrap();
        assert_eq!(browser.run("Promise.resolve(6 * 7)").unwrap(), 42);
        assert!(
            browser
                .run("missing.name")
                .unwrap_err()
                .to_string()
                .contains("ReferenceError")
        );
        browser.go("data:text/html,<title>ok</title>").unwrap();
        assert_eq!(
            browser
                .wait_for("document.title", Duration::from_secs(5))
                .unwrap(),
            Some("ok".into())
        );
        assert_eq!(
            browser
                .wait_for("null", Duration::from_millis(300))
                .unwrap(),
            None
        );
        drop(browser);
        assert!(find_tab(&profile).is_none(), "the window is still open");
        fs::remove_dir_all(profile).unwrap();
    }

    #[test]
    fn connects_only_to_a_chrome_on_this_computer() {
        for address in [
            "http://evil.example:9222",
            "http://127.0.0.1",
            "http://127.0.0.1:9222/x",
            "http://127.0.0.1:1@evil.example",
        ] {
            let error = Browser::attach(address).err().unwrap().to_string();
            assert!(error.contains("must look like"), "{address}: {error}");
        }
    }
}
