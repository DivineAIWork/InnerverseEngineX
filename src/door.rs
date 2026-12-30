//! The port that a server's website looks for on this computer: `GET /hello` on the first free one of `PORTS`.
//!
//! It only answers the website of the server that this EngineX belongs to. Any other page gets nothing, so it cannot read the code or learn that
//! EngineX is here. It does no work and takes no orders: connecting goes through the server with the code.

use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use axum::{Json, Router};
use serde_json::json;
use std::ops::RangeInclusive;
use std::sync::{Arc, Mutex};

/// Part of docs/SERVER.md: websites look at these.
pub const PORTS: RangeInclusive<u16> = 47810..=47819;

#[derive(Default)]
pub struct Now {
    /// The code on the screen, while nobody has typed it.
    pub code: Option<String>,
    pub connected: bool,
}

pub type Shared = Arc<Mutex<Now>>;

#[derive(Clone)]
struct Door {
    site: String,
    now: Shared,
}

/// None when every port is taken by something else.
pub async fn open(site: &str, now: Shared, only: Option<u16>) -> Option<u16> {
    let ports: Vec<u16> = only.map_or_else(|| PORTS.collect(), |p| vec![p]);
    for port in ports {
        let Ok(listener) = tokio::net::TcpListener::bind(("127.0.0.1", port)).await else { continue };
        let app = Router::new().route("/hello", any(hello)).with_state(Door { site: site.to_string(), now });
        tokio::spawn(async move { let _ = axum::serve(listener, app).await; });
        return Some(port);
    }
    None
}

/// Is EngineX open on this computer already?
pub async fn already(site: &str) -> bool {
    let Ok(http) = reqwest::Client::builder().timeout(std::time::Duration::from_millis(700)).build() else { return false };
    let looks = PORTS.map(|p| http.get(format!("http://127.0.0.1:{p}/hello")).header("Origin", site).send());
    for r in futures_util::future::join_all(looks).await.into_iter().flatten() {
        if r.json::<serde_json::Value>().await.is_ok_and(|v| v["app"] == "enginex") {
            return true;
        }
    }
    false
}

async fn hello(State(d): State<Door>, method: Method, h: HeaderMap) -> Response {
    let text = |k: HeaderName| h.get(k).and_then(|v| v.to_str().ok()).unwrap_or_default();
    // The name in the address too: another website can point its own name at this computer.
    let here = text(header::HOST).split(':').next().is_some_and(|n| n == "127.0.0.1" || n == "localhost");
    if !here || text(header::ORIGIN) != d.site {
        return (StatusCode::FORBIDDEN, "EngineX is open on this computer.").into_response();
    }
    let mut r = match method {
        Method::GET => {
            let now = d.now.lock().unwrap();
            Json(json!({ "app": "enginex", "version": env!("CARGO_PKG_VERSION"), "name": crate::machine::name(),
                "connected": now.connected, "code": now.code })).into_response()
        }
        Method::OPTIONS => StatusCode::NO_CONTENT.into_response(),
        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    };
    let out = r.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&d.site) {
        out.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, v);
    }
    out.insert(header::VARY, HeaderValue::from_static("Origin"));
    out.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    // Browsers ask this before a website may reach a program on the same computer.
    out.insert(HeaderName::from_static("access-control-allow-private-network"), HeaderValue::from_static("true"));
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_the_right_website_gets_an_answer() {
        let now: Shared = Arc::new(Mutex::new(Now { code: Some("ABCD2345".into()), connected: false }));
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let port = open("https://video.example", now, Some(free)).await.unwrap();
        let get = |host: &str, origin: Option<&str>| {
            let mut r = reqwest::Client::new().get(format!("http://127.0.0.1:{port}/hello")).header("Host", host);
            if let Some(o) = origin { r = r.header("Origin", o); }
            r.send()
        };
        let ok = get("127.0.0.1", Some("https://video.example")).await.unwrap();
        assert_eq!(ok.headers()["access-control-allow-origin"], "https://video.example");
        assert_eq!(ok.json::<serde_json::Value>().await.unwrap()["code"], "ABCD2345");
        for (host, origin) in [("127.0.0.1", Some("https://evil.example")), ("evil.example", Some("https://video.example")), ("127.0.0.1", None)] {
            let r = get(host, origin).await.unwrap();
            assert_eq!(r.status(), 403);
            assert!(!r.text().await.unwrap().contains("ABCD"));
        }
    }
}
