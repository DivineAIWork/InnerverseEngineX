//! Draws a scene page in a hidden browser, frame by frame, and hands the pictures to the encoder (../inside.rs).
//!
//! A scene is split into a few ranges, and each range has a browser of its own. The page is told a time, it draws exactly
//! that moment, and a JPEG of it is taken, so a slow computer makes the same video as a fast one.
//!
//! It runs as a program of its own, started by EngineX with these words, and reads its job from the input:
//!   enginex draw --job -       {"serviceUrl", "url", "width", "height", "fps", "frames", "tabs", "chunkFrames", "crf",
//!                                 "preset", "jpegQ", "scene", "api"?, "startFrame"?, "frameStep"?}
//!   enginex draw --frames -    {"url", "width", "height", "times", "jpegQ"?, "scale"?, "api"?, "check"?, "seconds"?, "after"?}: a few still pictures
//! The answer is one line of JSON. Exit code 2 means that the job itself is wrong, and 1 means anything else.

mod cdp;
pub mod edge;
mod service;

use crate::room::With;
use anyhow::{bail, Context, Result};
use base64::Engine as _;
use serde_json::Value;
use std::sync::Arc;
use std::time::Instant;
use tokio::io::AsyncReadExt;

/// The browser that draws. An error when this computer has none that can.
pub fn find_browser() -> Result<String> {
    edge::find(None)
}

/// The part of the page a render shows: frame i is the page's frame `start + i * step`. A scene cut on the timeline
/// starts later; a faster one takes bigger steps.
#[derive(Clone, Copy)]
struct Part {
    start: f64,
    step: f64,
}

impl Part {
    fn time(&self, i: u32, fps: u32) -> f64 {
        (self.start + i as f64 * self.step) / fps as f64
    }
}

/// The pieces of one range: which job they are for, the number of its first piece, and how many pictures are in a piece.
struct Pieces {
    /// The name of the page's own object (see edge.rs).
    api: String,
    svc: Arc<service::Service>,
    job: String,
    base: u32,
    frames: u32,
}

async fn render_range(edge: &edge::Edge, url: &str, first: u32, last: u32, to: Pieces, (width, height, fps): (u32, u32, u32), jpeg_q: u32, part: Part) -> Result<()> {
    let tab = edge.open_tab(width, height).await?;
    let drawer = edge.drawer().await;
    tab.open_scene(url, &to.api).await?;

    // While the page draws the next moment, the last picture is unpacked and a full piece is sent.
    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(4);
    let (piece_tx, mut piece_rx) = tokio::sync::mpsc::channel::<(u32, Vec<u8>)>(2);
    let Pieces { api, svc, job, base, frames } = to;
    let sender = tokio::spawn(async move {
        while let Some((index, body)) = piece_rx.recv().await {
            svc.chunk(&job, index, body).await?;
        }
        anyhow::Ok(())
    });
    let packer = tokio::task::spawn_blocking(move || -> Result<()> {
        let mut piece: Vec<u8> = Vec::new();
        let (mut inside, mut next) = (0u32, base);
        while let Some(b64) = rx.blocking_recv() {
            base64::engine::general_purpose::STANDARD.decode_vec(b64.as_bytes(), &mut piece)?;
            inside += 1;
            if inside == frames {
                if piece_tx.blocking_send((next, std::mem::take(&mut piece))).is_err() { break; } // the sender failed
                next += 1;
                inside = 0;
            }
        }
        if inside > 0 { let _ = piece_tx.blocking_send((next, piece)); }
        Ok(())
    });

    let mut res: Result<()> = Ok(());
    for i in first..last {
        if let Err(e) = tab.seek(&api, part.time(i, fps)).await { res = Err(e); break; }
        match tab.capture_b64(jpeg_q).await {
            Ok(x) => if tx.send(x).await.is_err() { break }, // the packer failed; its error surfaces below
            Err(e) => { res = Err(e); break; }
        }
        // Without its drawing process a browser goes on with empty pictures, so a long scene is not drawn to its end.
        if i % 30 == 29 && drawer.is_some() && edge.drawer().await != drawer { break; }
    }
    drop(tx);
    let packed = packer.await?;
    let sent = sender.await?;
    if res.is_ok() && drawer.is_some() && edge.drawer().await != drawer {
        res = Err(anyhow::anyhow!("the browser's drawing process stopped, so pictures may be missing"));
    }
    tab.close().await;
    res.and(packed).and(sent)
}

/// Everything after `enginex draw`.
pub async fn run(argv: Vec<String>) -> Result<()> {
    let src = argv.get(1).map_or("-", String::as_str);
    let done = match argv.first().map(String::as_str) {
        Some("--frames") => run_frames(src).await,
        Some("--job") => run_job(src).await,
        _ => bail!("use --job or --frames"),
    };
    match done {
        Ok(v) => println!("{v}"),
        Err(e) => {
            eprintln!("{e:#}");
            let bad_input = e.chain().any(|c| c.to_string().starts_with("job: "));
            std::process::exit(if bad_input { 2 } else { 1 });
        }
    }
    Ok(())
}

/// What EngineX chose to draw with.
fn with() -> With {
    With::of(&std::env::var("ENGINEX_DRAW").unwrap_or_default())
}

/// One scene to one MP4.
async fn run_job(src: &str) -> Result<Value> {
    let text = if src == "-" {
        let mut s = String::new();
        tokio::io::stdin().read_to_string(&mut s).await?;
        s
    } else {
        std::fs::read_to_string(src).with_context(|| format!("job: cannot read {src}"))?
    };
    let j: Value = serde_json::from_str(&text).context("job: not JSON")?;
    let num = |k: &str| j[k].as_u64().with_context(|| format!("job: {k} must be a number"));
    let text_of = |k: &str| j[k].as_str().filter(|s| !s.is_empty()).with_context(|| format!("job: {k} is required"));
    let (width, height, fps, frames) = (num("width")? as u32, num("height")? as u32, num("fps")? as u32, num("frames")? as u32);
    if width == 0 || height == 0 || fps == 0 || frames == 0 || width > 4096 || height > 4096 || fps > 120 {
        bail!("job: width, height, fps and frames must be sensible");
    }
    let url = text_of("url")?;
    let scene = text_of("scene")?;
    let api = api_of(&j)?;
    let base = text_of("serviceUrl")?;
    let tabs = (j["tabs"].as_u64().unwrap_or(2).clamp(1, 16) as u32).min(frames);
    let chunk_frames = j["chunkFrames"].as_u64().unwrap_or(60).clamp(1, 600) as u32;
    let crf = j["crf"].as_u64().unwrap_or(18).min(51) as u32;
    let preset = j["preset"].as_str().unwrap_or("medium");
    let jpeg_q = j["jpegQ"].as_u64().unwrap_or(92).clamp(30, 100) as u32;
    let part = Part {
        start: j["startFrame"].as_f64().filter(|x| x.is_finite() && *x >= 0.0).unwrap_or(0.0),
        step: j["frameStep"].as_f64().filter(|x| x.is_finite() && *x > 0.0).unwrap_or(1.0),
    };

    let svc = Arc::new(service::Service::new(base)?);
    let dims = (width, height, fps);
    let t0 = Instant::now();
    let job = svc.start(width, height, fps, frames, crf, preset, scene).await?;
    let edges = futures_util::future::try_join_all((0..tabs).map(|_| edge::Edge::launch(None, with()))).await;
    let edges = match edges {
        Ok(e) => e,
        Err(e) => {
            svc.abort(&job).await;
            return Err(e);
        }
    };
    let work = encode_job(&svc, &job, &edges, url, &api, frames, tabs, chunk_frames, dims, jpeg_q, part, t0);
    let out = work.await;
    if out.is_err() { svc.abort(&job).await; }
    futures_util::future::join_all(edges.into_iter().map(|e| e.close())).await;
    out
}

#[allow(clippy::too_many_arguments)]
async fn encode_job(svc: &Arc<service::Service>, job: &str, edges: &[edge::Edge], url: &str, api: &str, frames: u32, tabs: u32,
    chunk_frames: u32, dims: (u32, u32, u32), jpeg_q: u32, part: Part, t0: Instant) -> Result<Value> {
    let job = job.to_string();
    let mut futs = Vec::new();
    let mut chunk_base = 0u32;
    for r in 0..tabs {
        let first = frames * r / tabs;
        let last = frames * (r + 1) / tabs;
        let to = Pieces { api: api.to_string(), svc: svc.clone(), job: job.clone(), base: chunk_base, frames: chunk_frames };
        chunk_base += (last - first).div_ceil(chunk_frames);
        futs.push(render_range(&edges[r as usize], url, first, last, to, dims, jpeg_q, part));
    }
    let results = futures_util::future::join_all(futs).await;
    let capture_s = t0.elapsed().as_secs_f64();
    for r in results { r?; }
    let tf = Instant::now();
    let done = svc.finish(&job, chunk_base).await?;
    if done.frames != frames as u64 { bail!("the encoder made {} frames, expected {frames}", done.frames); }
    Ok(serde_json::json!({
        "frames": done.frames, "seconds": done.seconds, "bytes": done.bytes, "tabs": tabs, "chunks": chunk_base,
        "captureSeconds": (capture_s * 100.0).round() / 100.0, "finishSeconds": (tf.elapsed().as_secs_f64() * 100.0).round() / 100.0,
    }))
}

/// The name of the page's own object. It becomes a part of a script, so only a plain name is taken.
fn api_of(j: &Value) -> Result<String> {
    let name = j["api"].as_str().unwrap_or("enginex");
    if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$') {
        bail!("job: api must be the name of an object on the page");
    }
    Ok(name.to_string())
}

/// A few still frames of one scene page, scaled down, as base64 JPEGs.
async fn run_frames(src: &str) -> Result<Value> {
    let text = if src == "-" {
        let mut s = String::new();
        tokio::io::stdin().read_to_string(&mut s).await?;
        s
    } else {
        std::fs::read_to_string(src).with_context(|| format!("job: cannot read {src}"))?
    };
    let j: Value = serde_json::from_str(&text).context("job: not JSON")?;
    let num = |k: &str| j[k].as_u64().with_context(|| format!("job: {k} must be a number"));
    let (width, height) = (num("width")? as u32, num("height")? as u32);
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        bail!("job: width and height must be sensible");
    }
    let url = j["url"].as_str().filter(|s| !s.is_empty()).context("job: url is required")?;
    let times: Vec<f64> = j["times"].as_array().map(|a| a.iter().filter_map(Value::as_f64).filter(|t| t.is_finite() && *t >= 0.0).collect()).unwrap_or_default();
    if times.is_empty() || times.len() > 12 {
        bail!("job: give 1 to 12 times");
    }
    let jpeg_q = j["jpegQ"].as_u64().unwrap_or(70).clamp(30, 100) as u32;
    let scale = j["scale"].as_f64().unwrap_or(0.35).clamp(0.1, 1.0);
    let api = api_of(&j)?;
    let script = |k: &str| j[k].as_str().filter(|s| !s.is_empty());
    let edge = edge::Edge::launch(None, with()).await?;
    let out = async {
        let tab = edge.open_tab(width, height).await?;
        tab.open_scene(url, &api).await?;
        let mut frames = vec![];
        for t in &times {
            tab.seek(&api, *t).await?;
            let issues = match script("check") { Some(c) => tab.page.eval(c).await.unwrap_or(Value::Null), None => Value::Null };
            frames.push(serde_json::json!({ "t": t, "jpeg": tab.capture_scaled_b64(jpeg_q, scale).await?, "issues": issues }));
        }
        // Same t, same picture: seek back to the first time from the last and compare.
        tab.seek(&api, times[0]).await?;
        let again = tab.capture_scaled_b64(jpeg_q, scale).await?;
        let deterministic = frames.first().and_then(|f| f["jpeg"].as_str()) == Some(again.as_str());
        // The check runs through the whole scene too, because some faults only show between the times someone looks at.
        // Each finding is told once, with the first time it is seen.
        let mut found: Vec<(f64, String)> = vec![];
        let report = match script("after") { Some(a) => tab.page.eval(a).await?, None => Value::Null };
        let end = script("check").and(j["seconds"].as_f64()).filter(|s| s.is_finite() && *s > 0.0).unwrap_or(0.0).min(180.0);
        let step = (end / 48.0).max(0.4);
        let mut t = step / 2.0;
        let began = std::time::Instant::now(); // a heavy 3D page draws slowly: stop looking after a while
        while t < end && found.len() < 12 && began.elapsed().as_secs() < 15 {
            tab.seek(&api, t).await?;
            for i in tab.page.eval(script("check").unwrap_or("null")).await.unwrap_or(Value::Null).as_array().into_iter().flatten().filter_map(Value::as_str) {
                if !found.iter().any(|(_, f)| f == i) {
                    found.push(((t * 10.0).round() / 10.0, i.to_string()));
                }
            }
            t += step;
        }
        tab.close().await;
        anyhow::Ok((frames, deterministic, found, report))
    }
    .await;
    edge.close().await;
    let (frames, deterministic, found, report) = out?;
    let through: Vec<Value> = found.into_iter().map(|(t, what)| serde_json::json!({ "from": t, "what": what })).collect();
    Ok(serde_json::json!({ "frames": frames, "deterministic": deterministic, "through": through, "report": report }))
}
