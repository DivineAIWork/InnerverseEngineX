//! The window of EngineX (view.html): what it is doing, the numbers that connect an app, and the scenes that are made now.
//!
//! The page is shown by the browser that draws, in a window of its own. It comes from a port of its own, and its address
//! has a long random key, so that no website and no other page can read the numbers. When the window is closed, EngineX ends.
//! Without a window, everything here only remembers what it is told, and the terminal shows the same in words.

use anyhow::{Context, Result};
use axum::extract::{Path as At, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use serde::Serialize;
use serde_json::Value;
use std::convert::Infallible;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tokio::sync::watch;
use uuid::Uuid;

/// Finished scenes that stay in the list.
const SHOWN: usize = 4;

#[derive(Serialize, Clone, PartialEq, Debug)]
struct Job {
    #[serde(skip)]
    id: Uuid,
    name: String,
    /// 0 to 1.
    part: f64,
    /// working, done or failed.
    state: &'static str,
    seconds: u64,
}

#[derive(Serialize, Clone, Default)]
struct View {
    /// starting, pairing, connected or failed.
    state: &'static str,
    /// What is being done while EngineX starts, or what went wrong.
    words: String,
    /// How much of a download is here, 0 to 100.
    percent: Option<u64>,
    /// The numbers, or the longer code of a server that was named.
    code: String,
    offline: bool,
    jobs: Vec<Job>,
    finished: u64,
    parts: Value,
    version: &'static str,
}

static VIEW: LazyLock<watch::Sender<View>> = LazyLock::new(|| watch::Sender::new(View { state: "starting", version: env!("CARGO_PKG_VERSION"), ..View::default() }));
/// Becomes true when the person closes the window.
static CLOSED: LazyLock<watch::Sender<bool>> = LazyLock::new(|| watch::Sender::new(false));

fn change(f: impl FnOnce(&mut View)) {
    VIEW.send_modify(f);
}

pub fn starting(words: &str) {
    change(|v| (v.state, v.words, v.percent) = ("starting", words.into(), None));
}

/// `percent` is None while nobody knows how large the download is.
pub fn downloading(name: &str, percent: Option<u64>) {
    let words = format!("EngineX is getting {name}. This happens only once.");
    VIEW.send_if_modified(|v| {
        let new = v.words != words || v.percent != percent;
        (v.words, v.percent) = (words, percent);
        new
    });
}

pub fn parts(specs: &Value) {
    change(|v| v.parts = specs.clone());
}

pub fn pairing(code: &str) {
    change(|v| (v.state, v.words, v.code, v.offline) = ("pairing", String::new(), code.into(), false));
}

/// The numbers were typed, or the app could not be connected.
pub fn note(words: &str) {
    change(|v| v.words = words.into());
}

pub fn connected() {
    change(|v| (v.state, v.words, v.offline) = ("connected", String::new(), false));
    change(|v| v.code.clear());
}

pub fn offline(yes: bool) {
    change(|v| v.offline = yes);
}

pub fn failed(words: &str) {
    change(|v| (v.state, v.words, v.percent) = ("failed", words.into(), None));
}

pub fn job(id: Uuid, name: &str) {
    change(|v| v.jobs.push(Job { id, name: name.into(), part: 0.0, state: "working", seconds: 0 }));
}

pub fn part(id: Uuid, part: f64) {
    change(|v| v.jobs.iter_mut().filter(|j| j.id == id).for_each(|j| j.part = part.clamp(j.part, 1.0)));
}

pub fn ended(id: Uuid, good: bool, seconds: u64) {
    change(|v| {
        v.finished += u64::from(good);
        for j in v.jobs.iter_mut().filter(|j| j.id == id) {
            (j.state, j.seconds) = (if good { "done" } else { "failed" }, seconds);
        }
        let mut old = v.jobs.iter().filter(|j| j.state != "working").count().saturating_sub(SHOWN);
        v.jobs.retain(|j| j.state == "working" || old == 0 || { old -= 1; false });
    });
}

/// It is not needed any more, so it leaves the list.
pub fn stopped(id: Uuid) {
    change(|v| v.jobs.retain(|j| j.id != id));
}

pub fn all_stopped() {
    change(|v| v.jobs.clear());
}

/// Waits until the person closes the window. Without a window that never happens.
pub async fn closed() {
    let _ = CLOSED.subscribe().wait_for(|c| *c).await;
}

#[derive(Clone)]
struct Page {
    key: Arc<str>,
    looking: Arc<AtomicUsize>,
}

impl Page {
    /// Another website can point its own name at this computer, so the name in the address is looked at too.
    fn knows(&self, key: &str, h: &HeaderMap) -> bool {
        key == &*self.key && h.get(header::HOST).and_then(|v| v.to_str().ok()).is_some_and(|v| v.starts_with("127.0.0.1:"))
    }
}

struct Looking(Arc<AtomicUsize>);

impl Drop for Looking {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

async fn page(State(p): State<Page>, At(key): At<String>, h: HeaderMap) -> Response {
    if !p.knows(&key, &h) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let only = "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
    ([(header::CONTENT_SECURITY_POLICY, only), (header::CACHE_CONTROL, "no-store"), (header::REFERRER_POLICY, "no-referrer")], Html(include_str!("view.html"))).into_response()
}

async fn icon(State(p): State<Page>, At(key): At<String>, h: HeaderMap) -> Response {
    if !p.knows(&key, &h) {
        return StatusCode::NOT_FOUND.into_response();
    }
    ([(header::CONTENT_TYPE, "image/png")], include_bytes!("../packaging/icon.png").as_slice()).into_response()
}

/// The page gets everything at once, and again after every change.
async fn news(State(p): State<Page>, At(key): At<String>, h: HeaderMap) -> Response {
    if !p.knows(&key, &h) {
        return StatusCode::NOT_FOUND.into_response();
    }
    p.looking.fetch_add(1, Ordering::Relaxed);
    let mut views = VIEW.subscribe();
    views.mark_changed();
    let news = futures_util::stream::unfold((views, Looking(p.looking.clone())), |(mut views, looking)| async move {
        views.changed().await.ok()?;
        let text = serde_json::to_string(&*views.borrow_and_update()).ok()?;
        Some((Ok::<_, Infallible>(Event::default().data(text)), (views, looking)))
    });
    // A page that is gone is only noticed when something is sent to it.
    Sse::new(news).keep_alive(KeepAlive::new().interval(Duration::from_secs(1))).into_response()
}

async fn serve() -> Result<(String, Arc<AtomicUsize>)> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.context("The window of EngineX could not be made")?;
    let key = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let url = format!("http://127.0.0.1:{}/{key}/", listener.local_addr()?.port());
    let looking = Arc::<AtomicUsize>::default();
    let app = Router::new().route("/{key}/", get(page)).route("/{key}/icon.png", get(icon)).route("/{key}/news", get(news))
        .with_state(Page { key: key.into(), looking: looking.clone() });
    tokio::spawn(async move { let _ = axum::serve(listener, app).await; });
    Ok((url, looking))
}

/// Opens the window. `closed` tells when the person has closed it.
pub async fn open(folder: &Path) -> Result<()> {
    let (url, looking) = serve().await?;
    let own = crate::render::find_browser().ok().and_then(|b| {
        tokio::process::Command::new(b)
            .args([&format!("--app={url}"), &format!("--user-data-dir={}", folder.join("window").display())])
            .args([
                "--window-size=460,720", "--no-first-run", "--no-default-browser-check", "--disable-extensions", "--disable-sync", "--disable-background-mode",
                "--disable-component-update", "--disable-background-networking", "--disable-default-apps", "--disable-breakpad", "--password-store=basic",
                "--no-service-autorun", "--disable-search-engine-choice-screen", "--edge-skip-compat-layer-relaunch", "--disk-cache-size=1048576",
                "--disable-features=msSleepingTabs,msEdgeSidebarV2,Translate,MediaRouter,DestroyProfileOnBrowserClose",
            ])
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
            .kill_on_drop(true).spawn().ok()
    });
    // Without Edge or Chrome the page opens in the browser that the person uses, where a tab may rest for a while.
    let patience = if own.is_some() { 3 } else { 60 };
    if own.is_none() {
        crate::machine::open_page(&url);
    }
    tokio::spawn(async move {
        if let Some(mut window) = own {
            let _ = window.wait().await;
        } else {
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
        // Some browsers hand the page to another of their programs and end. Then the page itself says that it is there.
        let mut gone = 0;
        while gone < patience {
            tokio::time::sleep(Duration::from_secs(1)).await;
            gone = if looking.load(Ordering::Relaxed) > 0 { 0 } else { gone + 1 };
        }
        CLOSED.send_replace(true);
    });
    Ok(())
}

/// Brings the window of the EngineX that is open already to the front. False when it has none.
pub fn to_front() -> bool {
    #[cfg(windows)]
    // SAFETY: both names end with a zero, and a window that is gone by then does no harm.
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let window = FindWindowW(wide("Chrome_WidgetWin_1").as_ptr(), wide("EngineX").as_ptr());
        if !window.is_null() {
            if IsIconic(window) != 0 {
                ShowWindow(window, SW_RESTORE);
            }
            SetForegroundWindow(window);
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_the_window_can_read_the_numbers() {
        pairing("123456");
        let (url, looking) = serve().await.unwrap();
        let http = reqwest::Client::new();
        let page = http.get(&url).send().await.unwrap();
        assert!(page.headers()["content-security-policy"].to_str().unwrap().contains("frame-ancestors 'none'"));
        assert!(page.headers().get("access-control-allow-origin").is_none());
        let mut news = http.get(format!("{url}news")).send().await.unwrap();
        assert!(String::from_utf8_lossy(&news.chunk().await.unwrap().unwrap()).contains("\"code\":\"123456\""));
        assert_eq!(looking.load(Ordering::Relaxed), 1);
        assert_eq!(http.get(format!("{url}news")).header("Host", "evil.example").send().await.unwrap().status(), 404);
        let port = url.split('/').nth(2).unwrap();
        for guess in ["", "x/", "x/news"] {
            assert_eq!(http.get(format!("http://{port}/{guess}")).send().await.unwrap().status(), 404);
        }

        // The list keeps what is being made, and only the newest of the rest.
        let ids: Vec<Uuid> = (0..8).map(|_| Uuid::new_v4()).collect();
        ids.iter().for_each(|id| job(*id, "Scene"));
        part(ids[7], 0.5);
        part(ids[7], 0.2);
        ids[..7].iter().for_each(|id| ended(*id, true, 3));
        let v = VIEW.borrow().clone();
        assert_eq!((v.jobs.len(), v.finished, v.jobs.last().unwrap().part), (SHOWN + 1, 7, 0.5));
        assert_eq!(v.jobs[0].id, ids[3]);
    }
}
