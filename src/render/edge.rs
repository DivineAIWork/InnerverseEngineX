//! Starts the installed Microsoft Edge or Google Chrome without a window, and opens pages in it.

use super::cdp::Cdp;
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::process::{Child, Command};

/// Where the browser is looked for when ENGINEX_BROWSER is not set: Edge or Chrome on Windows and macOS, and Edge, Chrome or
/// Chromium on Linux (Edge and Chrome can play H.264 videos inside a page; the Chromium of a Linux distribution often cannot).
pub const EDGE_PATHS: &[&str] = &[
    r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
    r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    r"C:\Program Files\Google\Chrome\Application\chrome.exe",
    r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
    "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/usr/bin/microsoft-edge-stable",
    "/usr/bin/microsoft-edge",
    "/usr/bin/google-chrome-stable",
    "/usr/bin/google-chrome",
    "/usr/bin/chromium",
    "/opt/google/chrome/chrome",
];

pub fn find(exe: Option<&str>) -> Result<String> {
    if let Some(e) = exe {
        return Ok(e.to_string());
    }
    match std::env::var("ENGINEX_BROWSER").ok().filter(|p| !p.trim().is_empty()) {
        Some(p) => Ok(p),
        None => Ok(EDGE_PATHS.iter().find(|p| std::path::Path::new(p).exists())
            .context("No browser found: install Microsoft Edge (or Chrome), or set ENGINEX_BROWSER")?.to_string()),
    }
}

pub struct Edge {
    child: Child,
    pub port: u16,
    pub browser: Arc<Cdp>,
    profile: PathBuf,
}

impl Edge {
    pub async fn launch(exe: Option<&str>, extra: &[String]) -> Result<Edge> {
        let exe = find(exe)?;
        static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let profile = std::env::temp_dir().join(format!("enginex-browser-{}-{}", std::process::id(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&profile);
        std::fs::create_dir_all(&profile)?;
        // Every page is drawn on time and in full, whether anybody looks at it or not.
        let child = Command::new(&exe)
            .args([
                "--headless",
                "--remote-debugging-port=0",
                &format!("--user-data-dir={}", profile.display()),
                "--no-first-run", "--no-default-browser-check", "--disable-extensions", "--disable-sync",
                "--disable-component-update", "--disable-default-apps", "--disable-field-trial-config", "--disable-background-networking", "--disable-back-forward-cache",
                "--disable-breakpad", "--disable-hang-monitor", "--disable-popup-blocking", "--metrics-recording-only",
                "--password-store=basic", "--no-service-autorun", "--disable-search-engine-choice-screen",
                "--edge-skip-compat-layer-relaunch", "--allow-pre-commit-input",
                // CDPScreenshotNewSurface is what makes Page.captureScreenshot fast and exact;
                // without it every picture can take over a second.
                "--enable-features=CDPScreenshotNewSurface",
                "--disable-features=PaintHolding,MediaRouter,DestroyProfileOnBrowserClose,TcpPortRandomizationWin,Translate",
                // Three minutes after it starts, Edge measures how well this machine could run its own AI: two cores for
                // over a minute, per browser. Naming the class skips that.
                "--optimization-guide-performance-class=1",
                "--hide-scrollbars", "--mute-audio",
                "--disable-background-timer-throttling", "--disable-renderer-backgrounding",
                "--disable-backgrounding-occluded-windows", "--disable-ipc-flooding-protection",
                "--force-color-profile=srgb", "--autoplay-policy=no-user-gesture-required",
                "--ignore-gpu-blocklist", "--enable-unsafe-swiftshader",
                "--window-size=1920,1080",
            ])
            .args(extra)
            .arg("about:blank")
            .kill_on_drop(true)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .with_context(|| format!("could not start {exe}"))?;

        // Edge writes "<port>\n<browser ws path>" to DevToolsActivePort once the endpoint is up.
        let file = profile.join("DevToolsActivePort");
        let t0 = Instant::now();
        let (port, path) = loop {
            if let Ok(s) = std::fs::read_to_string(&file) {
                let mut l = s.lines();
                if let (Some(p), Some(w)) = (l.next(), l.next()) {
                    break (p.trim().parse::<u16>()?, w.trim().to_string());
                }
            }
            if t0.elapsed() > Duration::from_secs(20) {
                bail!("The browser did not open its DevTools port in 20 seconds");
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        };
        let browser = Cdp::connect(&format!("ws://127.0.0.1:{port}{path}")).await?;
        Ok(Edge { child, port, browser, profile })
    }

    /// The process that draws for every tab. A browser starts a new one when it dies, and a 3D scene is blank from then on.
    pub async fn drawer(&self) -> Option<u64> {
        let r = self.browser.call("SystemInfo.getProcessInfo", json!({})).await.ok()?;
        r["processInfo"].as_array()?.iter().find(|p| p["type"] == "GPU")?["id"].as_u64()
    }

    pub async fn close(mut self) {
        let _ = tokio::time::timeout(Duration::from_secs(3), self.browser.call("Browser.close", json!({}))).await;
        let _ = tokio::time::timeout(Duration::from_secs(5), self.child.wait()).await;
        let _ = self.child.kill().await;
        // Child processes release the profile a little after the browser exits.
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.profile).is_ok() || !self.profile.exists() { break; }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }

    /// A new tab in its own browser context (separate cookies and storage).
    pub async fn open_tab(&self, width: u32, height: u32) -> Result<Tab> {
        let ctx = self.browser.call("Target.createBrowserContext", json!({ "disposeOnDetach": true })).await?;
        let ctx_id = ctx["browserContextId"].as_str().context("no browserContextId")?.to_string();
        let t = self.browser
            .call("Target.createTarget", json!({ "url": "about:blank", "browserContextId": ctx_id, "width": width, "height": height }))
            .await?;
        let target_id = t["targetId"].as_str().context("no targetId")?.to_string();
        let page = Cdp::connect(&format!("ws://127.0.0.1:{}/devtools/page/{}", self.port, target_id)).await?;
        page.call("Emulation.setDeviceMetricsOverride",
            json!({ "width": width, "height": height, "deviceScaleFactor": 1, "mobile": false })).await?;
        page.call("Page.enable", json!({})).await?;
        page.call("Inspector.enable", json!({})).await?; // says when the page's process is gone
        // A background tab otherwise gets throttled frames.
        page.call("Emulation.setFocusEmulationEnabled", json!({ "enabled": true })).await?;
        Ok(Tab { page, ctx_id, browser: self.browser.clone(), width, height })
    }
}

pub struct Tab {
    pub page: Arc<Cdp>,
    ctx_id: String,
    browser: Arc<Cdp>,
    width: u32,
    height: u32,
}

/// The longest one picture may take. The slowest 3D frames take seconds; a browser whose drawing process died never answers.
const FRAME_WAIT: Duration = Duration::from_secs(180);

/// The page has an object (`window.enginex`, or the name that the job gives) with `ready`, `seek(t)` and maybe `error`.
const READY_JS: &str = r#"new Promise(resolve => {
  const t0 = performance.now();
  const check = () => {
    const h = window.API;
    if (h && h.error) return resolve({ error: h.error });
    if (performance.now() - t0 > 55000) return resolve({ error: h ? 'The scene did not finish setting up in time.' : 'The page has no window.API, so EngineX cannot tell it the time.' });
    if (h) { Promise.resolve(h.ready).then(() => resolve(h.error ? { error: h.error } : { ok: true }), e => resolve({ error: String(e && e.stack || e) })); return; }
    setTimeout(check, 50);
  };
  check();
})"#;

impl Tab {
    /// Opens the page and waits until it is ready.
    pub async fn open_scene(&self, url: &str, api: &str) -> Result<()> {
        self.page.call("Page.navigate", json!({ "url": url })).await?;
        let t0 = Instant::now();
        loop {
            // Wait for the scene document's load event before evaluating in it.
            let st = self.page.eval("location.href === 'about:blank' ? 'blank' : document.readyState").await;
            if let Ok(Value::String(s)) = &st {
                if s == "complete" {
                    break;
                }
            }
            if t0.elapsed() > Duration::from_secs(60) {
                bail!("the scene page did not load in 60 seconds: {url}");
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        let r = self.page.eval(&READY_JS.replace("API", api)).await?;
        if let Some(e) = r.get("error") {
            bail!("scene error: {e}");
        }
        Ok(())
    }

    pub async fn seek(&self, api: &str, t: f64) -> Result<()> {
        let v = self.page.eval(&format!("Promise.resolve(window.{api}.seek({t})).then(() => window.{api}.error || null)")).await?;
        if !v.is_null() {
            bail!("scene error at t={t}: {v}");
        }
        Ok(())
    }

    /// One JPEG of the whole page, still as base64 text.
    pub async fn capture_b64(&self, quality: u32) -> Result<String> {
        let mut r = self.page.call_within(FRAME_WAIT, "Page.captureScreenshot", json!({
            "format": "jpeg", "quality": quality, "optimizeForSpeed": true, "fromSurface": true,
            "captureBeyondViewport": false,
            "clip": { "x": 0, "y": 0, "width": self.width, "height": self.height, "scale": 1 }
        })).await?;
        match r.get_mut("data").map(Value::take) {
            Some(Value::String(s)) => Ok(s),
            _ => bail!("captureScreenshot returned no data"),
        }
    }

    /// A smaller JPEG of the whole viewport (`scale` of the real size), for a quick look.
    pub async fn capture_scaled_b64(&self, quality: u32, scale: f64) -> Result<String> {
        let mut r = self.page.call("Page.captureScreenshot", json!({
            "format": "jpeg", "quality": quality, "fromSurface": true, "captureBeyondViewport": false,
            "clip": { "x": 0, "y": 0, "width": self.width, "height": self.height, "scale": scale }
        })).await?;
        match r.get_mut("data").map(Value::take) {
            Some(Value::String(s)) => Ok(s),
            _ => bail!("captureScreenshot returned no data"),
        }
    }

    pub async fn close(self) {
        let _ = self.browser.call("Target.disposeBrowserContext", json!({ "browserContextId": self.ctx_id })).await;
    }
}
