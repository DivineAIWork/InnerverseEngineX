//! Everything EngineX says to a server (docs/SERVER.md). It always calls the server; the server never calls this computer.

use crate::machine;
use anyhow::{bail, Context, Result};
use axum::body::Bytes;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use uuid::Uuid;

/// The server does not know this computer (any more): it shows a new code.
#[derive(Debug)]
pub struct Forgotten;

impl std::fmt::Display for Forgotten {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("This computer is not connected any more.")
    }
}

impl std::error::Error for Forgotten {}

#[derive(Clone)]
pub struct Server {
    http: reqwest::Client,
    api: String,
    /// The website of the server.
    site: String,
    /// Where the token is kept.
    file: PathBuf,
    token: Arc<Mutex<Option<String>>>,
    /// What this computer has (scan.rs).
    specs: Arc<Value>,
}

impl Server {
    pub fn new(site: &str, api: &str, folder: &Path, specs: Value) -> Result<Server> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(120))
            .user_agent(concat!("EngineX/", env!("CARGO_PKG_VERSION")))
            .build()?;
        let file = folder.join("connection.json");
        // A token only goes to the server that gave it.
        let kept: Value = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
        let token = (kept["server"] == api).then(|| kept["token"].as_str().map(str::to_string)).flatten();
        Ok(Server { http, api: api.to_string(), site: site.to_string(), file, token: Arc::new(Mutex::new(token)), specs: Arc::new(specs) })
    }

    /// The server that this computer is connected to since an earlier time: (its website, where it is called).
    pub fn kept(folder: &Path) -> Option<(String, String)> {
        let v: Value = serde_json::from_slice(&std::fs::read(folder.join("connection.json")).ok()?).ok()?;
        v["token"].as_str()?;
        Some((v["site"].as_str()?.to_string(), v["server"].as_str()?.to_string()))
    }

    pub fn connected(&self) -> bool {
        self.token.lock().unwrap().is_some()
    }

    pub fn keep(&self, token: &str) -> Result<()> {
        let new = self.file.with_extension("new");
        let mut open = std::fs::OpenOptions::new();
        open.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
        std::io::Write::write_all(&mut open.open(&new)?, json!({ "server": self.api, "site": self.site, "token": token }).to_string().as_bytes())?;
        std::fs::rename(&new, &self.file)?;
        *self.token.lock().unwrap() = Some(token.to_string());
        Ok(())
    }

    pub fn forget(&self) {
        *self.token.lock().unwrap() = None;
        let _ = std::fs::remove_file(&self.file);
    }

    fn about(&self) -> Value {
        json!({ "name": machine::name(), "os": machine::system(), "version": env!("CARGO_PKG_VERSION"), "specs": *self.specs })
    }

    async fn post(&self, path: &str, body: &Value) -> Result<(u16, Value)> {
        let mut r = self.http.post(format!("{}/api/enginex/device/{path}", self.api)).json(body).timeout(Duration::from_secs(60));
        let token = self.token.lock().unwrap().clone();
        if let Some(t) = token {
            r = r.bearer_auth(t);
        }
        let r = r.send().await.map_err(|e| e.without_url()).context("the server did not answer")?;
        let status = r.status().as_u16();
        if status == 401 {
            return Err(Forgotten.into());
        }
        Ok((status, r.json().await.unwrap_or(Value::Null)))
    }

    async fn ask(&self, path: &str, body: &Value) -> Result<Value> {
        match self.post(path, body).await? {
            (200..=299, v) => Ok(v),
            (s, v) => bail!("{} ({s})", v["error"].as_str().unwrap_or("The server could not answer.")),
        }
    }

    /// A new code: (what the person types, the secret that proves it is this computer that asks).
    pub async fn code(&self) -> Result<(String, String)> {
        let v = self.ask("start", &self.about()).await?;
        let get = |k: &str| v[k].as_str().map(str::to_string).context("the server gave no code");
        Ok((get("code")?, get("secret")?))
    }

    /// The token once the person has typed the code; None while they have not. An error when the code is too old.
    pub async fn wait(&self, code: &str, secret: &str) -> Result<Option<String>> {
        let v = self.ask("wait", &json!({ "code": code, "secret": secret })).await?;
        Ok(v["token"].as_str().map(str::to_string))
    }

    pub async fn next(&self, free: usize, running: &[Uuid]) -> Result<Value> {
        let v = self.ask("next", &json!({ "about": self.about(), "free": free, "running": running })).await?;
        if let Some(t) = v["token"].as_str() {
            let _ = self.keep(t);
        }
        Ok(v)
    }

    pub async fn bye(&self) {
        let _ = tokio::time::timeout(Duration::from_secs(4), self.post("bye", &json!({}))).await;
    }

    pub async fn progress(&self, id: Uuid, part: f64, words: &str) {
        let _ = self.post(&format!("jobs/{id}/progress"), &json!({ "part": part, "words": words })).await;
    }

    pub async fn done(&self, id: Uuid, ending: &Value) {
        for wait in [1, 4, 10, 0] {
            match self.post(&format!("jobs/{id}/done"), ending).await {
                Ok((s, _)) if s < 500 => return,
                Err(e) if e.is::<Forgotten>() => return,
                _ => tokio::time::sleep(Duration::from_secs(wait)).await,
            }
        }
    }

    async fn bytes(&self, r: reqwest::RequestBuilder) -> Result<Bytes> {
        let mut last = None;
        for wait in [0, 1, 4] {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            let r = r.try_clone().context("a plain request")?;
            match r.send().await {
                Ok(r) if r.status().is_success() => match r.bytes().await {
                    Ok(b) => return Ok(b),
                    Err(e) => last = Some(anyhow::anyhow!(e.without_url())),
                },
                // A page may ask for a file that is not there; asking again does not bring it.
                Ok(r) if r.status().is_client_error() => bail!("a file is missing ({})", r.status().as_u16()),
                Ok(r) => last = Some(anyhow::anyhow!("a file could not be read ({})", r.status().as_u16())),
                Err(e) => last = Some(anyhow::anyhow!(e.without_url())),
            }
        }
        Err(last.expect("tried"))
    }

    /// A file of the project, for the scene of job `id`. The server answers with a link, and the token is not sent there.
    pub async fn file(&self, id: Uuid, path: &str) -> Result<Bytes> {
        let token = self.token.lock().unwrap().clone().ok_or(Forgotten)?;
        self.bytes(self.http.get(format!("{}/api/enginex/device/jobs/{id}/files/{}", self.api, encoded(path))).bearer_auth(token)).await
    }

    /// A file that is the same for everybody.
    pub async fn shared(&self, path: &str) -> Result<Bytes> {
        self.bytes(self.http.get(format!("{}/{}", self.api, encoded(path)))).await
    }

    pub async fn link(&self, url: &str) -> Result<Bytes> {
        self.bytes(self.http.get(url)).await
    }

    /// A large file straight to the disk; it has its name only once it is whole.
    pub async fn link_to(&self, url: &str, out: &Path) -> Result<()> {
        let mut last = None;
        for wait in [0, 2, 6] {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            let part = out.with_extension(format!("{}.part", Uuid::new_v4().simple()));
            let got = async {
                let mut r = self.http.get(url).send().await.map_err(|e| e.without_url())?.error_for_status().map_err(|e| e.without_url())?;
                let mut f = tokio::fs::File::create(&part).await?;
                while let Some(b) = r.chunk().await.map_err(|e| e.without_url())? {
                    tokio::io::AsyncWriteExt::write_all(&mut f, &b).await?;
                }
                tokio::io::AsyncWriteExt::flush(&mut f).await?;
                drop(f);
                tokio::fs::rename(&part, out).await?;
                anyhow::Ok(())
            };
            match got.await {
                Ok(()) => return Ok(()),
                Err(e) => last = Some(e),
            }
            let _ = tokio::fs::remove_file(&part).await;
        }
        Err(last.expect("tried")).context("a scene could not be downloaded")
    }

    /// Puts a finished file where the server wants it.
    pub async fn upload(&self, url: &str, file: &Path, kind: &str) -> Result<u64> {
        let mut last = None;
        for wait in [0, 3, 10] {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            let f = tokio::fs::File::open(file).await?;
            let size = f.metadata().await?.len();
            let r = self.http.put(url).header("Content-Type", kind).header("Content-Length", size).body(f).send().await;
            match r {
                Ok(r) if r.status().is_success() => return Ok(size),
                Ok(r) => last = Some(anyhow::anyhow!("the storage answered {}", r.status().as_u16())),
                Err(e) => last = Some(anyhow::anyhow!(e.without_url())),
            }
        }
        Err(last.expect("tried")).context("the finished file could not be sent")
    }
}

/// A path for an address, with every sign that would mean something else in it written out.
fn encoded(path: &str) -> String {
    path.split('/').map(|p| percent_encoding::utf8_percent_encode(p, percent_encoding::NON_ALPHANUMERIC).to_string()).collect::<Vec<_>>().join("/")
}
