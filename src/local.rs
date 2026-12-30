//! `enginex render video.json -o video.mp4`: a video from pages in a folder, without any server (docs/VIDEO-FILE.md).

use crate::host::Host;
use crate::sound::Sound;
use crate::work::Worker;
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Semaphore;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Video {
    width: u32,
    height: u32,
    #[serde(default = "thirty")]
    fps: u32,
    /// 14 is almost perfect and large, 28 is small.
    #[serde(default = "eighteen")]
    crf: u32,
    #[serde(default)]
    preset: Option<String>,
    /// The name of the pages' own object, `enginex` when it is not given.
    #[serde(default)]
    api: Option<String>,
    scenes: Vec<OneScene>,
    #[serde(default)]
    sound: Option<Value>,
    #[serde(default)]
    cover: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OneScene {
    page: String,
    seconds: f64,
}

fn thirty() -> u32 {
    30
}

fn eighteen() -> u32 {
    18
}

/// Relative links in the page start from its own folder, as they do when it is opened in a browser.
fn with_base(html: &str, page: &str) -> String {
    let folder = page.rsplit_once('/').map_or(String::new(), |(f, _)| format!("{f}/"));
    let base = format!("<base href=\"{{{{files}}}}{folder}\">");
    let lower = html.to_ascii_lowercase();
    // `<header>` is not the head.
    let head = lower.match_indices("<head").find(|(i, _)| lower[i + 5..].starts_with(['>', ' ', '\n', '\r', '\t']));
    match head.and_then(|(i, _)| lower[i..].find('>').map(|e| i + e + 1)) {
        Some(at) => format!("{}{base}{}", &html[..at], &html[at..]),
        None => format!("<!doctype html><html><head>{base}</head><body>{html}</body></html>"),
    }
}

pub async fn render(worker: &Worker, file: &Path, out: &Path, at_once: usize) -> Result<()> {
    let text = std::fs::read_to_string(file).with_context(|| format!("{} cannot be read", file.display()))?;
    let v: Video = serde_json::from_str(&text).with_context(|| format!("{} is not as it should be", file.display()))?;
    if v.scenes.is_empty() {
        bail!("{} has no scenes", file.display());
    }
    if let Some(s) = &v.sound {
        serde_json::from_value::<Sound>(s.clone()).context("the sound is not as it should be")?;
    }
    let began = std::time::Instant::now();
    let root = file.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).canonicalize()?;
    let run = Uuid::new_v4();
    let places = Arc::new(Semaphore::new(at_once));
    let mut keys = vec![];
    let mut seconds = 0.0;
    let mut scenes = tokio::task::JoinSet::new();
    for (i, s) in v.scenes.iter().enumerate() {
        let frames = (s.seconds * f64::from(v.fps)).round();
        if !(frames >= 1.0) {
            bail!("the scene {} has no length", s.page);
        }
        seconds += frames / f64::from(v.fps);
        let html = Host::folder(root.clone()).read(&s.page).await?;
        let html = with_base(&String::from_utf8(html).with_context(|| format!("{} is not a page", s.page))?, &s.page);
        let key = format!("{run}-{i}.mp4");
        keys.push(key.clone());
        let job = json!({ "kind": "scene", "name": s.page, "page": { "html": html, "api": v.api }, "width": v.width, "height": v.height, "fps": v.fps,
            "frames": frames as u64, "crf": v.crf, "preset": v.preset, "key": key });
        let (w, host, places, name) = (worker.clone(), Host::folder(root.clone()), places.clone(), s.page.clone());
        scenes.spawn(async move {
            let _place = places.acquire_owned().await?;
            println!("  {name}: started");
            let r = w.run(Uuid::new_v4(), &job, &Host::quiet(host)).await.with_context(|| name.clone())?;
            println!("  {name}: done, {} pictures in {} seconds", r["frames"], r["renderSeconds"]);
            anyhow::Ok(())
        });
    }
    let files: Vec<PathBuf> = keys.iter().map(|k| worker.folder.join("scenes").join(k)).collect();
    let made = async {
        while let Some(r) = scenes.join_next().await {
            r??;
        }
        let job = json!({ "kind": "video", "seconds": seconds, "scenes": keys.iter().map(|k| json!({ "key": k })).collect::<Vec<_>>(),
            "sound": v.sound, "cover": v.cover, "upload": out });
        worker.run(Uuid::new_v4(), &job, &Host::folder(root.clone())).await
    }
    .await;
    // They belong to this one run only.
    files.iter().for_each(|f| drop(std::fs::remove_file(f)));
    let r = made?;
    println!("\n{}: {:.1} seconds of video, made in {:.0} seconds", out.display(), r["seconds"].as_f64().unwrap_or(0.0), began.elapsed().as_secs_f64());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_in_a_page_start_from_its_folder() {
        assert_eq!(with_base("<html><head lang=en><title>x", "a/b.html"), "<html><head lang=en><base href=\"{{files}}a/\"><title>x");
        assert!(with_base("<header>x</header>", "b.html").starts_with("<!doctype html><html><head><base href=\"{{files}}\"></head><body><header>"));
    }
}
