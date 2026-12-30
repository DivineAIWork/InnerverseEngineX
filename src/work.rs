//! The three kinds of work (docs/JOBS.md): still pictures of a scene (`stills`), a scene as a video file (`scene`), and
//! scenes put together with their sound (`video`).

use crate::ffmpeg::Ffmpeg;
use crate::host::Host;
use crate::inside::{Inside, Page, Scene};
use crate::machine::{quietly, Running};
use crate::room::{Room, With};
use crate::{cover, sound};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

/// Pictures per piece.
const PIECE: u32 = 60;
/// Finished scenes are kept for the video, and for the next one after a small change. The oldest go first.
const KEEP_BYTES: u64 = 2 << 30;
const KEEP_FOR: Duration = Duration::from_secs(7 * 86_400);
/// The whole video is held in memory while its cover picture is put in, so a very long one is left without.
const COVER_UP_TO: u64 = 400 << 20;

#[derive(Clone)]
pub struct Worker {
    pub inside: Inside,
    pub ffmpeg: Ffmpeg,
    pub browser: String,
    pub folder: PathBuf,
    pub room: Room,
}

/// The page itself is broken, so no other computer could draw it either.
#[derive(Debug)]
pub struct BrokenScene(String);

impl std::fmt::Display for BrokenScene {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BrokenScene {}

fn about_graphics(error: &str) -> bool {
    let e = error.to_ascii_lowercase();
    ["webgl", "webgpu", "context lost", "gpu"].iter().any(|w| e.contains(w))
}

/// A file name for the `key` of a scene.
fn file_name(key: &str) -> String {
    key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect()
}

/// Makes the folders. `alone` also empties the working folder, after EngineX was closed in the middle.
pub fn tidy_up(folder: &Path, alone: bool) -> std::io::Result<()> {
    if alone {
        let _ = std::fs::remove_dir_all(folder.join("work"));
    }
    std::fs::create_dir_all(folder.join("work"))?;
    std::fs::create_dir_all(folder.join("scenes"))
}

fn make_room(folder: &Path) {
    let Ok(all) = std::fs::read_dir(folder.join("scenes")) else { return };
    let mut all: Vec<(SystemTime, u64, PathBuf)> = all.flatten().filter_map(|e| {
        let m = e.metadata().ok()?;
        Some((m.modified().ok()?, m.len(), e.path()))
    }).collect();
    all.sort_by_key(|x| std::cmp::Reverse(x.0));
    let mut sum = 0;
    for (at, size, path) in all {
        sum += size;
        if sum > KEEP_BYTES || at.elapsed().is_ok_and(|a| a > KEEP_FOR) {
            let _ = std::fs::remove_file(path);
        }
    }
}

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Worker {
    pub async fn run(&self, id: Uuid, job: &Value, host: &Host) -> Result<Value> {
        match job["kind"].as_str() {
            Some("stills" | "scene") => self.scene(id, job, host).await,
            Some("video") => self.video(id, job, host).await,
            _ => bail!("This EngineX is too old for this work. Get the newest version."),
        }
    }

    /// Where a finished scene is kept. The same key means the same scene, so a server puts everything that matters in it.
    fn kept(&self, key: Option<&str>) -> Result<PathBuf> {
        let key = key.filter(|k| !k.is_empty() && k.len() <= 180).context("a scene has no key")?;
        Ok(self.folder.join("scenes").join(file_name(key)))
    }

    async fn scene(&self, id: Uuid, job: &Value, host: &Host) -> Result<Value> {
        let place = self.room.enter(id).await;
        let began = Instant::now();
        let look = job["kind"] == "stills";
        let page: Page = serde_json::from_value(job["page"].clone()).context("the page of the job")?;
        let work = self.folder.join("work").join(id.to_string());
        tokio::fs::create_dir_all(&work).await?;
        let out = if look { work.join("none") } else { self.kept(job["key"].as_str())? };
        let sound = match job["sound"].as_str() {
            Some(url) => {
                let f = work.join("sound");
                host.read_to(url, &f).await.context("the sound of the scene")?;
                Some(f)
            }
            None => None,
        };
        let name = job["name"].as_str().unwrap_or("scene");
        let (api, query) = (page.api.clone().unwrap_or_else(|| "enginex".into()), page.query.clone());
        let opened = self.inside.open(id, Scene::new(page, host.clone(), work.clone(), out.clone(), sound));
        let url = self.inside.page_url(id, name, &query);
        let mut order = if look {
            json!({ "url": url, "api": api, "width": job["width"], "height": job["height"], "times": job["times"], "scale": job["scale"].as_f64().unwrap_or(0.35),
                "jpegQ": 70, "check": job["check"], "seconds": job["seconds"], "after": job["after"] })
        } else {
            json!({ "serviceUrl": self.inside.base, "scene": id, "url": url, "api": api, "width": job["width"], "height": job["height"], "fps": job["fps"],
                "frames": job["frames"], "tabs": place.browsers, "chunkFrames": PIECE, "crf": job["crf"].as_u64().unwrap_or(18), "preset": job["preset"].as_str().unwrap_or("medium"),
                "startFrame": job["start"].as_f64().unwrap_or(0.0), "frameStep": job["step"].as_f64().unwrap_or(1.0) })
        };
        let drawn = self.draw_somehow(if look { "--frames" } else { "--job" }, &mut order, &work, &opened.scene.pieces);
        tokio::pin!(drawn);
        let pieces = (job["frames"].as_f64().unwrap_or(1.0) / f64::from(PIECE)).max(1.0);
        let mut tick = tokio::time::interval(Duration::from_secs(3));
        let most = Duration::from_secs(if look { 300 } else { 3600 });
        let mut r = loop {
            tokio::select! {
                r = &mut drawn => break r?,
                _ = tick.tick(), if !look => {
                    let part = f64::from(opened.scene.pieces.load(Ordering::Relaxed)) / pieces;
                    host.progress(0.05 + 0.85 * part.min(1.0), "rendering on your computer").await;
                }
                _ = tokio::time::sleep(most.saturating_sub(began.elapsed())) => bail!("{name} took too long"),
            }
        };
        if !look {
            if let Some(to) = job["upload"].as_str() {
                host.put(&out, to, "video/mp4").await?;
            }
            r["renderSeconds"] = json!((began.elapsed().as_secs_f64() * 100.0).round() / 100.0);
            let folder = self.folder.clone();
            tokio::task::spawn_blocking(move || make_room(&folder));
        }
        Ok(r)
    }

    /// Draws with the best graphics card, and when that fails with the next way that this computer has.
    async fn draw_somehow(&self, how: &str, order: &mut Value, work: &Path, pieces: &std::sync::atomic::AtomicU32) -> Result<Value> {
        let mut failed = vec![];
        let mut last = None;
        for with in self.room.ways() {
            pieces.store(0, Ordering::Relaxed);
            match self.draw(how, order, work, with).await {
                Ok(r) => {
                    failed.iter().for_each(|w| self.room.failed(*w));
                    return Ok(r);
                }
                // The page is wrong in the same way everywhere, unless it could not get its 3D picture.
                Err(e) if e.is::<BrokenScene>() && !about_graphics(&e.to_string()) => return Err(e),
                Err(e) => {
                    println!("  Drawing with {} did not work: {e:#}.", with.told());
                    failed.push(with);
                    // It may have been too much for the computer, so the next try is a smaller one.
                    order["tabs"] = json!(order["tabs"].as_u64().unwrap_or(1).min(2));
                    last.get_or_insert(e);
                }
            }
        }
        Err(last.context("nothing could draw the scene")?)
    }

    /// Draws in a program of its own, which is this same one with other words after its name.
    async fn draw(&self, how: &str, order: &Value, work: &Path, with: With) -> Result<Value> {
        let mut c = tokio::process::Command::new(std::env::current_exe()?);
        c.args(["draw", how, "-"]).env("ENGINEX_KEY", self.inside.key()).env("ENGINEX_BROWSER", &self.browser).env("ENGINEX_DRAW", with.word())
            // The browsers keep their own files there, and they go with the scene.
            .env("TMP", work).env("TEMP", work).env("TMPDIR", work)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = quietly(&mut c).spawn().context("the drawing part could not be started")?;
        let mut running = Running(child.id());
        let mut stdin = child.stdin.take().context("no input")?;
        stdin.write_all(order.to_string().as_bytes()).await?;
        drop(stdin);
        let o = child.wait_with_output().await?;
        running.0 = None;
        if !o.status.success() {
            let err = String::from_utf8_lossy(&o.stderr);
            // An error of the page can have many lines, and the first one says what is wrong.
            let line = err.lines().find(|l| l.contains("scene error")).or_else(|| err.lines().rev().find(|l| !l.trim().is_empty())).unwrap_or("the drawing stopped");
            let line: String = line.trim().chars().take(400).collect();
            if o.status.code() == Some(2) || line.contains("scene error") {
                return Err(BrokenScene(line).into());
            }
            bail!(line);
        }
        let out = String::from_utf8_lossy(&o.stdout);
        out.lines().rev().find_map(|l| serde_json::from_str(l).ok()).context("the drawing gave no result")
    }

    async fn video(&self, id: Uuid, job: &Value, host: &Host) -> Result<Value> {
        let work = Temp(self.folder.join("work").join(id.to_string()));
        tokio::fs::create_dir_all(&work.0).await?;
        host.progress(0.05, "getting the scenes").await;
        let mut parts = vec![];
        for s in job["scenes"].as_array().into_iter().flatten() {
            let f = self.kept(s["key"].as_str())?;
            if !f.is_file() {
                host.read_to(s["url"].as_str().context("a scene is missing")?, &f).await?;
            }
            parts.push(f);
        }
        if parts.is_empty() {
            bail!("the video has no scenes");
        }

        let seconds = job["seconds"].as_f64().filter(|s| *s > 0.0).context("the video has no length")?;
        host.progress(0.3, "mixing the sound").await;
        let mut report = Value::Null;
        let wav = match &job["sound"] {
            Value::Null => None,
            s => {
                let began = Instant::now();
                let mut s: sound::Sound = serde_json::from_value(s.clone()).context("the sound of the job")?;
                if s.seconds <= 0.0 {
                    s.seconds = (seconds - s.lead).max(0.0);
                }
                let (wav, mix) = sound::make(s, |url| async move { host.read(&url).await }).await?;
                let f = work.0.join("sound.wav");
                tokio::fs::write(&f, wav).await?;
                report = mix;
                report["mixSeconds"] = json!((began.elapsed().as_secs_f64() * 100.0).round() / 100.0);
                Some(f)
            }
        };

        host.progress(0.5, "putting the video together").await;
        let began = Instant::now();
        let mut video = work.0.join("pictures.mp4");
        let frames = self.ffmpeg.join(&parts, None, &work.0, &video).await?;
        if let Some(f) = &wav {
            let both = work.0.join("video.mp4");
            let n = self.ffmpeg.join(&[video], Some((f, seconds)), &work.0, &both).await?;
            if n != frames {
                bail!("the video has {n} pictures, expected {frames}");
            }
            video = both;
        }
        let mut covered = false;
        if let Some(url) = job["cover"].as_str() {
            if tokio::fs::metadata(&video).await?.len() < COVER_UP_TO {
                let picture = host.read(url).await?;
                let plain = tokio::fs::read(&video).await?;
                if let Some(b) = tokio::task::spawn_blocking(move || cover::embed(&plain, &picture)).await? {
                    video = work.0.join("covered.mp4");
                    tokio::fs::write(&video, b).await?;
                    covered = true;
                }
            }
        }
        let took = began.elapsed().as_secs_f64();
        host.progress(0.7, "sending the finished video").await;
        if let (Some(f), Some(to)) = (&wav, job["soundUpload"].as_str()) {
            host.put(f, to, "audio/wav").await?;
        }
        let bytes = host.put(&video, job["upload"].as_str().context("no place for the video")?, "video/mp4").await?;
        Ok(json!({ "frames": frames, "seconds": (seconds * 1000.0).round() / 1000.0, "bytes": bytes, "joinSeconds": (took * 100.0).round() / 100.0,
            "mix": report, "cover": covered }))
    }
}
