//! What this computer has and how fast it really is, so that whoever makes a video can choose scenes that suit it.
//!
//! Names of parts say little about that, so a flat page, a 3D page and the encoder are also measured. It takes a few
//! seconds, and the result is kept for a month. Nothing in it says who the person is or what is on the computer.

use crate::render::edge::Edge;
use crate::room::With;
use crate::work::Worker;
use crate::{machine, render};
use anyhow::Result;
use serde_json::{json, Value};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

const KEPT: Duration = Duration::from_secs(30 * 86_400);
/// The size of the measured pictures.
const SIZE: (u32, u32) = (1920, 1080);

/// The parts, without measuring anything.
fn parts(folder: &Path, scenes: usize) -> Value {
    json!({
        "processor": machine::processor(), "threads": std::thread::available_parallelism().map_or(1, |n| n.get()),
        "memoryMb": machine::memory_mb(), "freeDiskMb": machine::free_disk_mb(folder), "scenes": scenes,
    })
}

/// `docs/SERVER.md` lists the fields. Measured again after a month, with a new EngineX, or in a computer with other parts.
pub async fn specs(worker: &Worker, again: bool) -> Value {
    let file = worker.folder.join("scan.json");
    let mut specs = parts(&worker.folder, worker.room.most());
    let same = |old: &Value| old["version"] == env!("CARGO_PKG_VERSION") && ["processor", "threads", "memoryMb"].iter().all(|k| old["specs"][*k] == specs[*k]);
    let fresh = std::fs::metadata(&file).and_then(|m| m.modified()).is_ok_and(|t| SystemTime::now().duration_since(t).is_ok_and(|d| d < KEPT));
    let kept = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).filter(|o| !again && fresh && same(o));
    let measured = match kept {
        Some(mut old) => old["specs"].take(),
        None => {
            crate::view::starting("It is looking at how fast this computer is. This takes a few seconds.");
            println!("Looking at how fast this computer is. This takes a few seconds.");
            measure(worker).await
        }
    };
    for k in ["graphics", "graphicsHardware", "webgl2", "maxTexture", "h264", "speed"] {
        if !measured[k].is_null() {
            specs[k] = measured[k].clone();
        }
    }
    // A measurement that did not work is tried again the next time.
    if specs["speed"]["encode"].is_number() && specs["speed"]["flat"].is_number() {
        let _ = std::fs::write(&file, json!({ "version": env!("CARGO_PKG_VERSION"), "specs": specs }).to_string());
    }
    specs
}

async fn measure(worker: &Worker) -> Value {
    let mut out = json!({ "speed": {} });
    for with in With::ALL {
        if let Ok(Ok(v)) = tokio::time::timeout(Duration::from_secs(45), draw(&worker.browser, with)).await {
            out = v;
            break;
        }
    }
    if let Ok(e) = worker.ffmpeg.speed(SIZE).await {
        out["speed"]["encode"] = json!(rounded(e));
    }
    out
}

fn rounded(n: f64) -> f64 {
    (n * 10.0).round() / 10.0
}

async fn draw(browser: &str, with: With) -> Result<Value> {
    let edge = Edge::launch(Some(browser), with).await?;
    let out = async {
        let tab = edge.open_tab(SIZE.0, SIZE.1).await?;
        let page = percent_encoding::utf8_percent_encode(include_str!("scan.html"), percent_encoding::NON_ALPHANUMERIC);
        tab.open_scene(&format!("data:text/html,{page}"), "enginex").await?;
        let mut v = tab.page.eval("window.enginex.about()").await?;
        let name = v["graphics"].as_str().unwrap_or("").to_string();
        v["graphics"] = json!(readable(&name));
        v["graphicsHardware"] = json!(v["webgl2"] == true && !["swiftshader", "llvmpipe", "softpipe", "basic render"].iter().any(|s| name.to_ascii_lowercase().contains(s)));
        v["speed"] = json!({ "flat": rounded(pictures(&tab).await?) });
        if tab.page.eval("window.enginex.solid()").await? == true {
            v["speed"]["webgl"] = json!(rounded(pictures(&tab).await?));
        }
        Ok(v)
    }
    .await;
    edge.close().await;
    out
}

/// Pictures in a second. The first ones only warm up, and a slow computer is not kept busy for long.
async fn pictures(tab: &render::edge::Tab) -> Result<f64> {
    let one = async |i: u32| -> Result<()> {
        tab.seek("enginex", f64::from(i) / 30.0).await?;
        tab.capture_b64(90).await.map(drop)
    };
    one(0).await?;
    one(1).await?;
    let (began, mut n) = (Instant::now(), 0);
    while n < 60 && (n == 0 || began.elapsed() < Duration::from_secs(3)) {
        n += 1;
        one(n + 1).await?;
    }
    Ok(f64::from(n) / began.elapsed().as_secs_f64())
}

/// "ANGLE (Intel, Intel(R) UHD Graphics (0x00009A60) Direct3D11 vs_5_0 ps_5_0, D3D11)" is "Intel(R) UHD Graphics".
fn readable(name: &str) -> String {
    let inner = name.strip_prefix("ANGLE (").and_then(|n| n.split(", ").nth(1)).unwrap_or(name);
    let end = [" (0x", " Direct3D", " OpenGL", "ANGLE Metal Renderer: "].iter().filter_map(|m| inner.find(m).filter(|i| *i > 0)).min().unwrap_or(inner.len());
    inner[..end].trim_start_matches("ANGLE Metal Renderer: ").trim().chars().take(100).collect()
}

/// For the person who asked with `enginex scan`.
pub fn told(s: &Value) -> String {
    let text = |k: &str| s[k].as_str().filter(|t| !t.is_empty()).unwrap_or("unknown").to_string();
    let gb = |k: &str| s[k].as_u64().map_or("unknown".into(), |m| format!("{:.0} GB", m as f64 / 1024.0));
    let speed = |k: &str| s["speed"][k].as_f64().map_or("could not be measured".into(), |n| format!("{n} pictures a second"));
    format!("Processor     {} ({} threads)\nMemory        {}\nFree space    {}\nGraphics      {}{}\nAt once       up to {} scenes, when there is room\n\nMeasured with pictures of 1920 x 1080, one browser at a time:\nFlat scenes   {}\n3D scenes     {}\nEncoding      {}",
        text("processor"), s["threads"], gb("memoryMb"), gb("freeDiskMb"), text("graphics"),
        if s["graphicsHardware"] == false { ", drawn by the processor" } else { "" }, s["scenes"], speed("flat"), speed("webgl"), speed("encode"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graphics_have_readable_names() {
        assert_eq!(readable("ANGLE (Intel, Intel(R) UHD Graphics (0x00009A60) Direct3D11 vs_5_0 ps_5_0, D3D11)"), "Intel(R) UHD Graphics");
        assert_eq!(readable("ANGLE (Apple, ANGLE Metal Renderer: Apple M2, Unspecified Version)"), "Apple M2");
        assert_eq!(readable("ANGLE (NVIDIA Corporation, NVIDIA GeForce RTX 3060/PCIe/SSE2, OpenGL 4.5.0)"), "NVIDIA GeForce RTX 3060/PCIe/SSE2");
        assert_eq!(readable(""), "");
    }
}
