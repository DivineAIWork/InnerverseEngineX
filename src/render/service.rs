//! Sends the pictures of a scene to the encoder in ../inside.rs: `start`, pieces in any order (`chunk?index=N`), `finish`.

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::time::Duration;

pub const TOKEN_ENV: &str = "ENGINEX_KEY";

pub struct Service {
    http: reqwest::Client,
    base: String,
    token: String,
}

/// What `finish` reports.
#[derive(Debug, Clone, Copy)]
pub struct Encoded {
    pub frames: u64,
    pub seconds: f64,
    pub bytes: u64,
}

impl Service {
    pub fn new(base: &str) -> Result<Service> {
        let token = std::env::var(TOKEN_ENV).ok().filter(|t| !t.trim().is_empty())
            .with_context(|| format!("{TOKEN_ENV} is missing"))?;
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            // finish covers the encode tail, the audio mux and the upload.
            .timeout(Duration::from_secs(30 * 60))
            .build()?;
        Ok(Service { http, base: base.trim_end_matches('/').to_string(), token: token.trim().to_string() })
    }

    async fn call(&self, req: reqwest::RequestBuilder, what: &str) -> Result<Value> {
        let r = req.bearer_auth(&self.token).send().await.with_context(|| format!("{what}: the encoder did not answer"))?;
        let status = r.status();
        let body = r.text().await.unwrap_or_default();
        if !status.is_success() {
            // The service's errors are short and never carry a link.
            let msg = serde_json::from_str::<Value>(&body).ok()
                .and_then(|v| v["error"].as_str().map(str::to_string))
                .unwrap_or_else(|| body.chars().take(300).collect());
            bail!("{what}: {} {msg}", status.as_u16());
        }
        Ok(if body.is_empty() { Value::Null } else { serde_json::from_str(&body)? })
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn start(&self, width: u32, height: u32, fps: u32, frames: u32, crf: u32, preset: &str, scene: &str) -> Result<String> {
        let v = self.call(self.http.post(format!("{}/encode/start", self.base)).json(&json!({
            "width": width, "height": height, "fps": fps, "frames": frames, "crf": crf, "preset": preset, "scene": scene,
        })), "start").await?;
        Ok(v["jobId"].as_str().context("start: no jobId")?.to_string())
    }

    /// Ends a job that will not be finished.
    pub async fn abort(&self, job: &str) {
        let req = self.http.delete(format!("{}/encode/{job}", self.base)).bearer_auth(&self.token)
            .timeout(Duration::from_secs(15));
        let _ = req.send().await;
    }

    /// One piece, sent again after a network error. "Already received" then means that the first try arrived.
    pub async fn chunk(&self, job: &str, index: u32, body: Vec<u8>) -> Result<()> {
        let url = format!("{}/encode/{job}/chunk?index={index}", self.base);
        let mut attempt = 0;
        loop {
            attempt += 1;
            let r = self.http.post(&url).bearer_auth(&self.token)
                .header("Content-Type", "application/octet-stream").body(body.clone()).send().await;
            match r {
                Ok(r) if r.status().is_success() => return Ok(()),
                Ok(r) if r.status().as_u16() == 409 && attempt > 1 => {
                    let t = r.text().await.unwrap_or_default();
                    if t.contains("already received") { return Ok(()); }
                    bail!("chunk {index}: 409 {t}");
                }
                Ok(r) if r.status().is_server_error() && attempt < 3 => {}
                Ok(r) => { let s = r.status().as_u16(); bail!("chunk {index}: {s} {}", r.text().await.unwrap_or_default()); }
                Err(e) if attempt < 3 => { eprintln!("  chunk {index}: retrying after {}", e.without_url()); }
                Err(e) => return Err(e.without_url()).with_context(|| format!("chunk {index}")),
            }
            tokio::time::sleep(Duration::from_millis(500 * attempt)).await;
        }
    }

    pub async fn finish(&self, job: &str, chunks: u32) -> Result<Encoded> {
        let v = self.call(self.http.post(format!("{}/encode/{job}/finish", self.base))
            .json(&json!({ "chunks": chunks })), "finish").await?;
        encoded(&v)
    }
}

fn encoded(v: &Value) -> Result<Encoded> {
    Ok(Encoded {
        frames: v["frames"].as_u64().context("no frames in the reply")?,
        seconds: v["seconds"].as_f64().unwrap_or(0.0),
        bytes: v["bytes"].as_u64().unwrap_or(0),
    })
}
