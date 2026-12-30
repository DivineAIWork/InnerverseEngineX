//! The port where the website of an app finds EngineX on this computer: the first free one of `PORTS`.
//!
//! `GET /hello` says that EngineX is here, and `POST /pair` connects the website once the person has typed the numbers from
//! this window there. While EngineX is connected, it only answers the website that it belongs to. It takes no work here:
//! that comes from the server, which EngineX calls itself.

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use axum::{Json, Router};
use ring::rand::SecureRandom;
use serde_json::{json, Value};
use std::ops::RangeInclusive;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

/// Part of docs/SERVER.md: websites look at these.
pub const PORTS: RangeInclusive<u16> = 47810..=47819;

/// A website that has the right numbers. It waits for the code of its own server.
pub struct Asked {
    pub site: String,
    pub answer: oneshot::Sender<Result<String, String>>,
}

struct Pairing {
    code: String,
    wrong: u32,
    tell: mpsc::UnboundedSender<Asked>,
}

#[derive(Default)]
pub struct Now {
    /// The website that EngineX belongs to.
    pub site: Option<String>,
    /// The server's code, when EngineX was opened with an address and nobody has typed the code yet.
    pub code: Option<String>,
    pub connected: bool,
    pairing: Option<Pairing>,
}

impl Now {
    pub fn of(site: &str) -> Now {
        Now { site: Some(site.to_string()), ..Now::default() }
    }
}

pub type Shared = Arc<Mutex<Now>>;

#[derive(Clone)]
struct Door {
    now: Shared,
    /// Wrong numbers are looked at one after another, and each of them takes longer.
    turn: Arc<tokio::sync::Mutex<()>>,
}

fn numbers() -> String {
    let mut b = [0u8; 8];
    ring::rand::SystemRandom::new().fill(&mut b).expect("random numbers");
    format!("{:06}", u64::from_le_bytes(b) % 1_000_000)
}

fn show(code: &str) {
    crate::view::pairing(code);
    println!("\nThis computer is ready. To connect it, type these numbers in the app that should use it:\n\n        {} {}\n", &code[..3], &code[3..]);
}

/// Shows the numbers and waits for a website that has them.
pub fn pairing(now: &Shared) -> mpsc::UnboundedReceiver<Asked> {
    let (tell, asked) = mpsc::unbounded_channel();
    let code = numbers();
    show(&code);
    *now.lock().unwrap() = Now { pairing: Some(Pairing { code, wrong: 0, tell }), ..Now::default() };
    asked
}

/// None when every port is taken by something else.
pub async fn open(now: Shared, only: Option<u16>) -> Option<u16> {
    let ports: Vec<u16> = only.map_or_else(|| PORTS.collect(), |p| vec![p]);
    for port in ports {
        let Ok(listener) = tokio::net::TcpListener::bind(("127.0.0.1", port)).await else { continue };
        let app = Router::new().route("/hello", any(hello)).route("/pair", any(pair)).with_state(Door { now, turn: Arc::default() });
        tokio::spawn(async move { let _ = axum::serve(listener, app).await; });
        return Some(port);
    }
    None
}

/// Is EngineX open on this computer already?
pub async fn already() -> bool {
    let Ok(http) = reqwest::Client::builder().timeout(Duration::from_millis(700)).build() else { return false };
    // Each answer is read at once: the ports where nobody is take the whole time, and it counts for the reading too.
    let looks = PORTS.map(|p| {
        let ask = http.get(format!("http://127.0.0.1:{p}/hello")).send();
        async { ask.await.ok()?.text().await.ok() }
    });
    futures_util::future::join_all(looks).await.into_iter().flatten().any(|t| t.starts_with("EngineX is open"))
}

/// The website that asks, when it may: any safe one while EngineX waits for its numbers, and later only its own.
fn asks(now: &Shared, h: &HeaderMap) -> Option<String> {
    let text = |k: HeaderName| h.get(k).and_then(|v| v.to_str().ok()).unwrap_or_default();
    // The name in the address too: another website can point its own name at this computer.
    let here = text(header::HOST).split(':').next().is_some_and(|n| n == "127.0.0.1" || n == "localhost");
    let site = text(header::ORIGIN);
    let now = now.lock().unwrap();
    let may = match &now.site {
        Some(own) => own == site,
        None => now.pairing.is_some() && crate::address(site).is_ok_and(|a| a == site),
    };
    (here && may).then(|| site.to_string())
}

/// What a browser wants to read before it gives an answer of this computer to a website.
fn open_to(site: &str, mut r: Response) -> Response {
    let out = r.headers_mut();
    if let Ok(v) = HeaderValue::from_str(site) {
        out.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, v);
    }
    out.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("content-type"));
    out.insert(header::VARY, HeaderValue::from_static("Origin"));
    out.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    // Browsers ask this before a website may reach a program on the same computer.
    out.insert(HeaderName::from_static("access-control-allow-private-network"), HeaderValue::from_static("true"));
    r
}

const NOT_YOURS: (StatusCode, &str) = (StatusCode::FORBIDDEN, "EngineX is open on this computer.");

async fn hello(State(d): State<Door>, method: Method, h: HeaderMap) -> Response {
    let Some(site) = asks(&d.now, &h) else { return NOT_YOURS.into_response() };
    let r = match method {
        Method::GET => {
            let now = d.now.lock().unwrap();
            let mut v = json!({ "app": "enginex", "version": env!("CARGO_PKG_VERSION"), "connected": now.connected, "pairing": now.pairing.is_some() });
            // A website that has not shown the numbers yet does not learn the name of this computer.
            if now.site.is_some() {
                v["name"] = json!(crate::machine::name());
                v["code"] = json!(now.code);
            }
            Json(v).into_response()
        }
        Method::OPTIONS => StatusCode::NO_CONTENT.into_response(),
        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    };
    open_to(&site, r)
}

async fn pair(State(d): State<Door>, method: Method, h: HeaderMap, body: Bytes) -> Response {
    let Some(site) = asks(&d.now, &h) else { return NOT_YOURS.into_response() };
    let r = match method {
        Method::POST => match paired(&d, &site, &body).await {
            Ok(code) => Json(json!({ "code": code, "name": crate::machine::name() })).into_response(),
            Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
        },
        Method::OPTIONS => StatusCode::NO_CONTENT.into_response(),
        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    };
    open_to(&site, r)
}

async fn paired(d: &Door, site: &str, body: &[u8]) -> Result<String, String> {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let typed: String = v["code"].as_str().unwrap_or("").chars().filter(char::is_ascii_digit).take(7).collect();
    let turn = d.turn.lock().await;
    let wrong = {
        let mut now = d.now.lock().unwrap();
        let p = now.pairing.as_mut().ok_or("EngineX is being connected already.")?;
        if p.code == typed {
            let (answer, code) = oneshot::channel();
            let tell = p.tell.clone();
            // The numbers work once.
            now.pairing = None;
            now.site = Some(site.to_string());
            Ok((tell.send(Asked { site: site.to_string(), answer }), code))
        } else {
            p.wrong += 1;
            if p.wrong % 5 == 0 {
                p.code = numbers();
                show(&p.code);
            }
            Err(p.wrong)
        }
    };
    match wrong {
        Ok((sent, code)) => {
            drop(turn);
            sent.map_err(|_| "EngineX is closing.")?;
            code.await.unwrap_or_else(|_| Err("EngineX could not be connected. Try it again.".into()))
        }
        Err(n) => {
            tokio::time::sleep(Duration::from_secs((1 << (n / 5).min(6)).min(60))).await;
            Err("These are not the numbers in the EngineX window. Look at them again and type them once more.".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn at(now: &Shared) -> u16 {
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        open(now.clone(), Some(free)).await.unwrap()
    }
    fn get(port: u16, host: &str, origin: Option<&str>) -> impl std::future::Future<Output = reqwest::Result<reqwest::Response>> {
        let mut r = reqwest::Client::new().get(format!("http://127.0.0.1:{port}/hello")).header("Host", host);
        if let Some(o) = origin { r = r.header("Origin", o); }
        r.send()
    }

    #[tokio::test]
    async fn only_the_right_website_gets_an_answer() {
        let now: Shared = Arc::new(Mutex::new(Now { site: Some("https://video.example".into()), code: Some("ABCD2345".into()), ..Now::default() }));
        let port = at(&now).await;
        let ok = get(port, "127.0.0.1", Some("https://video.example")).await.unwrap();
        assert_eq!(ok.headers()["access-control-allow-origin"], "https://video.example");
        assert_eq!(ok.json::<Value>().await.unwrap()["code"], "ABCD2345");
        for (host, origin) in [("127.0.0.1", Some("https://evil.example")), ("evil.example", Some("https://video.example")), ("127.0.0.1", None)] {
            let r = get(port, host, origin).await.unwrap();
            assert_eq!(r.status(), 403);
            assert!(!r.text().await.unwrap().contains("ABCD"));
        }
    }

    #[tokio::test]
    async fn a_website_with_the_numbers_is_connected_and_no_other() {
        let now: Shared = Arc::default();
        let mut asked = pairing(&now);
        let port = at(&now).await;
        // Before the numbers are typed, a website learns that EngineX is here and nothing about the computer.
        let v: Value = get(port, "127.0.0.1", Some("https://video.example")).await.unwrap().json().await.unwrap();
        assert_eq!((v["pairing"].as_bool(), v.get("name"), v.get("code")), (Some(true), None, None));
        assert_eq!(get(port, "127.0.0.1", Some("http://video.example")).await.unwrap().status(), 403);

        let send = |code: String| reqwest::Client::new().post(format!("http://127.0.0.1:{port}/pair")).header("Origin", "https://video.example").json(&json!({ "code": code })).send();
        let right = now.lock().unwrap().pairing.as_ref().unwrap().code.clone();
        let wrong = if right == "000000" { "000001" } else { "000000" };
        let no = send(wrong.into()).await.unwrap();
        assert_eq!(no.status(), 400);
        assert!(!no.text().await.unwrap().contains(&right));

        let server = tokio::spawn(async move {
            let a = asked.recv().await.unwrap();
            assert_eq!(a.site, "https://video.example");
            a.answer.send(Ok("ABCD2345".into())).unwrap();
        });
        let yes: Value = send(format!("{} {}", &right[..3], &right[3..])).await.unwrap().json().await.unwrap();
        server.await.unwrap();
        assert_eq!(yes["code"], "ABCD2345");
        // The numbers work once, and from now on only this website gets an answer.
        assert_eq!(send(right).await.unwrap().status(), 400);
        assert_eq!(get(port, "127.0.0.1", Some("https://other.example")).await.unwrap().status(), 403);
    }

    #[tokio::test]
    async fn the_numbers_change_after_five_wrong_ones() {
        let now: Shared = Arc::default();
        let _asked = pairing(&now);
        let code = || now.lock().unwrap().pairing.as_ref().unwrap().code.clone();
        let (d, first) = (Door { now: now.clone(), turn: Arc::default() }, code());
        now.lock().unwrap().pairing.as_mut().unwrap().wrong = 4;
        assert!(paired(&d, "https://video.example", b"{\"code\":\"\"}").await.is_err());
        assert_ne!(first, code());
    }
}
