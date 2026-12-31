//! The web client. Store adapters use the trait, so tests can replace the network.

use crate::error::{Error, Result};
use serde::de::DeserializeOwned;
use std::{
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

pub struct Request<'a> {
    pub method: &'static str,
    pub url: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    pub json: Option<String>,
}

impl<'a> Request<'a> {
    pub fn get(url: &'a str) -> Request<'a> {
        Request {
            method: "GET",
            url,
            headers: &[],
            json: None,
        }
    }

    pub fn post(url: &'a str, json: String) -> Request<'a> {
        Request {
            method: "POST",
            url,
            headers: &[],
            json: Some(json),
        }
    }

    /// The server name. Errors show this and never the full URL, because a cart URL contains the cart ID.
    pub fn host(&self) -> String {
        self.url
            .split('/')
            .nth(2)
            .unwrap_or("the store")
            .to_string()
    }
}

pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub fn json<T: DeserializeOwned>(&self) -> Result<T> {
        serde_json::from_str(&self.body)
            .map_err(|e| Error::data(format!("the store sent unexpected data: {e}")))
    }
}

pub trait Http: Send + Sync {
    /// Sends the request once. Returns every HTTP status as a response.
    fn send(&self, request: &Request) -> Result<Response>;

    /// Sends the request once. Gives an error for every status except 2xx.
    fn fetch(&self, request: &Request) -> Result<Response> {
        let response = self.send(request)?;
        let (host, status) = (request.host(), response.status);
        match status {
            200..=299 => Ok(response),
            401 | 403 | 429 => Err(Error::Refused { host, status }),
            _ => Err(Error::Status { host, status }),
        }
    }

    /// Reads a page. Tries a second time when the store has an error, because a read changes nothing.
    fn read(&self, url: &str) -> Result<Response> {
        match self.fetch(&Request::get(url)) {
            Err(Error::Network { .. } | Error::Status { status: 500.., .. }) => {
                thread::sleep(self.retry_pause());
                self.fetch(&Request::get(url))
            }
            result => result,
        }
    }

    fn retry_pause(&self) -> Duration {
        Duration::from_secs(4)
    }
}

/// Accepts only the address of a program on this computer. SETTING is the name of the variable that has it.
pub fn local_address<'a>(setting: &str, address: &'a str) -> Result<&'a str> {
    let address = address.trim_end_matches('/');
    ["http://127.0.0.1:", "http://localhost:"]
        .iter()
        .any(|start| {
            address
                .strip_prefix(start)
                .is_some_and(|port| port.parse::<u16>().is_ok())
        })
        .then_some(address)
        .ok_or_else(|| Error::input(format!("{setting} must look like http://127.0.0.1:9222")))
}

/// The real client. It waits between requests, so that a catalogue download does not load the store.
pub struct Client {
    agent: ureq::Agent,
    pause: Duration,
    next: Mutex<Instant>,
    /// Gets every request instead of the stores.
    fake: Option<String>,
}

impl Client {
    pub fn new(pause: Duration) -> Client {
        Client::build(pause, None)
    }

    /// A client for tests that cannot reach a store. It asks the fake stores at this address: a request for
    /// https://store.example/cart goes to http://127.0.0.1:PORT/store.example/cart.
    pub fn fake(address: &str) -> Client {
        Client::build(Duration::ZERO, Some(address.to_string()))
    }

    fn build(pause: Duration, fake: Option<String>) -> Client {
        let agent = ureq::Agent::config_builder()
            .https_only(fake.is_none())
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(45)))
            .user_agent("grocery-compare/1.0")
            .build()
            .into();
        Client {
            agent,
            pause,
            next: Mutex::new(Instant::now()),
            fake,
        }
    }

    fn wait(&self) {
        let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
        thread::sleep(next.saturating_duration_since(Instant::now()));
        *next = Instant::now() + self.pause;
    }
}

impl Http for Client {
    fn send(&self, request: &Request) -> Result<Response> {
        self.wait();
        let failed = |e: ureq::Error| Error::Network {
            host: request.host(),
            reason: e.to_string(),
        };
        let url = match &self.fake {
            Some(address) => format!("{address}/{}", request.url.replacen("https://", "", 1)),
            None => request.url.to_string(),
        };
        let mut builder = ureq::http::Request::builder()
            .method(request.method)
            .uri(url);
        for (name, value) in request.headers {
            builder = builder.header(*name, *value);
        }
        let mut response = match &request.json {
            Some(json) => self.agent.run(
                builder
                    .header("Content-Type", "application/json")
                    .body(json.as_str())
                    .map_err(|e| failed(e.into()))?,
            ),
            None => self
                .agent
                .run(builder.body(()).map_err(|e| failed(e.into()))?),
        }
        .map_err(failed)?;
        let headers = response
            .headers()
            .iter()
            .filter_map(|(name, value)| Some((name.to_string(), value.to_str().ok()?.to_string())))
            .collect();
        let body = response
            .body_mut()
            .with_config()
            .limit(32 << 20)
            .read_to_string()
            .map_err(failed)?;
        Ok(Response {
            status: response.status().as_u16(),
            headers,
            body,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct Always(u16);
    impl Http for Always {
        fn send(&self, _: &Request) -> Result<Response> {
            Ok(Response {
                status: self.0,
                headers: vec![("Cart-Token".into(), "t".into())],
                body: "{}".into(),
            })
        }
    }

    #[test]
    fn stops_when_the_store_refuses() {
        let request = Request::get("https://store.example/cart/secret-id");
        for status in [401, 403, 429] {
            let error = Always(status).fetch(&request).err().unwrap();
            assert!(matches!(error, Error::Refused { .. }));
            assert!(!error.to_string().contains("secret-id"));
        }
        assert!(matches!(
            Always(500).fetch(&request),
            Err(Error::Status { status: 500, .. })
        ));
        assert_eq!(
            Always(200).fetch(&request).unwrap().header("cart-token"),
            Some("t")
        );
    }

    #[test]
    fn reads_a_second_time_after_a_store_error_only() {
        struct Failing(u16, AtomicU32);
        impl Http for Failing {
            fn send(&self, _: &Request) -> Result<Response> {
                self.1.fetch_add(1, Ordering::Relaxed);
                Ok(Response {
                    status: self.0,
                    headers: vec![],
                    body: String::new(),
                })
            }
            fn retry_pause(&self) -> Duration {
                Duration::ZERO
            }
        }
        for (status, requests) in [(200, 1), (404, 1), (403, 1), (429, 1), (500, 2), (503, 2)] {
            let http = Failing(status, AtomicU32::new(0));
            let _ = http.read("https://store.example/");
            assert_eq!(http.1.into_inner(), requests, "HTTP {status}");
        }
    }

    #[test]
    fn a_fake_store_gets_the_request_instead_of_the_real_one() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.server_addr());
        thread::scope(|scope| {
            scope.spawn(|| {
                let request = server.recv().unwrap();
                let url = request.url().to_string();
                request
                    .respond(tiny_http::Response::from_string(url))
                    .unwrap();
            });
            let answer = Client::fake(&address)
                .send(&Request::get("https://store.example/cart?id=1"))
                .unwrap();
            assert_eq!(answer.body, "/store.example/cart?id=1");
        });
        // The real client sends a sign-in only over a private connection.
        let plain = Client::new(Duration::ZERO).send(&Request::get(&address));
        assert!(matches!(plain, Err(Error::Network { .. })));
    }

    #[test]
    fn accepts_only_an_address_on_this_computer() {
        assert_eq!(
            local_address("NAME", "http://localhost:80/").unwrap(),
            "http://localhost:80"
        );
        for address in [
            "http://evil.example:9222",
            "http://127.0.0.1",
            "http://127.0.0.1:9222/x",
            "http://127.0.0.1:1@evil.example",
        ] {
            let error = local_address("NAME", address).unwrap_err().to_string();
            assert!(error.contains("NAME must look like"), "{address}: {error}");
        }
    }

    #[test]
    fn waits_between_requests() {
        let client = Client::new(Duration::from_millis(40));
        let start = Instant::now();
        (0..3).for_each(|_| client.wait());
        assert!(start.elapsed() >= Duration::from_millis(80));
    }
}
