//! What the drawing part of EngineX talks to: the page with its files, and the encoder. It listens on 127.0.0.1 at a random
//! port, and the encoder asks for a key that only the drawing part is given.
//!
//!   /p/<job>/scene/<name>, /p/<job or project>/files/<path>, and the shared paths that the job allows
//!   /encode/start, /encode/<id>/chunk?index=N, /encode/<id>/finish, DELETE /encode/<id>

use crate::ffmpeg::{Encoder, Ffmpeg, Settings};
use crate::files;
use crate::host::Host;
use anyhow::{Context, Result};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio::sync::OnceCell;
use uuid::Uuid;

/// Stands in a page for the address of the project's files, which is only known here.
const FILES: &str = "{{files}}";

type Kept = Arc<OnceCell<Bytes>>;

/// How long shared files are kept before the server is asked again.
const SHARED_KEPT: Duration = Duration::from_secs(15 * 60);

/// `page` of a job (docs/JOBS.md).
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub html: String,
    #[serde(default)]
    pub project: String,
    /// What comes after the `?` of the page's address.
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub shared: Vec<String>,
    /// The name of the page's own object, `enginex` when it is not given.
    #[serde(default)]
    pub api: Option<String>,
}

/// One scene that is being drawn.
pub struct Scene {
    pub html: String,
    /// Pages may also call their files by this name.
    pub project: String,
    /// Beginnings of paths that are the same for all pages, such as "/lib/". Everything else is refused.
    pub shared: Vec<String>,
    pub host: Host,
    /// A folder of its own, and the file the encoder writes.
    pub work: PathBuf,
    pub out: PathBuf,
    /// The sound, when the scene's own file has it.
    pub sound: Option<PathBuf>,
    files: Mutex<HashMap<String, Kept>>,
    encode: tokio::sync::Mutex<Option<Encode>>,
    /// Pieces of the picture that have arrived.
    pub pieces: AtomicU32,
}

impl Scene {
    pub fn new(page: Page, host: Host, work: PathBuf, out: PathBuf, sound: Option<PathBuf>) -> Scene {
        let Page { html, project, shared, .. } = page;
        Scene { html, project, shared, host, work, out, sound, files: Mutex::default(), encode: tokio::sync::Mutex::new(None), pieces: AtomicU32::new(0) }
    }
}

/// Pieces arrive in any order and are given to ffmpeg in the right one.
struct Encode {
    encoder: Encoder,
    fps: f64,
    frames: u64,
    next: u32,
    early: BTreeMap<u32, PathBuf>,
}

struct Inner {
    ffmpeg: Ffmpeg,
    key: String,
    scenes: Mutex<HashMap<Uuid, Arc<Scene>>>,
    shared: Mutex<HashMap<String, (Instant, Kept)>>,
}

#[derive(Clone)]
pub struct Inside {
    inner: Arc<Inner>,
    pub base: String,
}

/// Takes the scene and everything it left on the disk away again.
pub struct Opened {
    inside: Inside,
    id: Uuid,
    pub scene: Arc<Scene>,
}

impl Drop for Opened {
    fn drop(&mut self) {
        self.inside.inner.scenes.lock().unwrap().remove(&self.id);
        let scene = self.scene.clone();
        tokio::spawn(async move {
            scene.encode.lock().await.take();
            // ffmpeg lets go of its files a moment after it ends.
            for _ in 0..20 {
                if tokio::fs::remove_dir_all(&scene.work).await.is_ok() || !scene.work.exists() { break; }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        });
    }
}

impl Inside {
    pub async fn start(ffmpeg: Ffmpeg) -> Result<Inside> {
        let inner = Arc::new(Inner { ffmpeg, key: Uuid::new_v4().simple().to_string(), scenes: Mutex::default(), shared: Mutex::default() });
        let app = Router::new()
            .route("/p/{page}/scene/{scene}", get(page))
            .route("/p/{page}/files/{*path}", get(file))
            .route("/encode/start", post(start))
            .route("/encode/{id}/chunk", post(chunk).layer(DefaultBodyLimit::max(512 << 20)))
            .route("/encode/{id}/finish", post(finish))
            .route("/encode/{id}", delete(abort))
            .fallback(shared)
            .with_state(inner.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.context("no free port on this computer")?;
        let base = format!("http://{}", listener.local_addr()?);
        tokio::spawn(async move { let _ = axum::serve(listener, app).await; });
        Ok(Inside { inner, base })
    }

    pub fn key(&self) -> &str {
        &self.inner.key
    }

    pub fn open(&self, id: Uuid, scene: Scene) -> Opened {
        let scene = Arc::new(scene);
        self.inner.scenes.lock().unwrap().insert(id, scene.clone());
        Opened { inside: self.clone(), id, scene }
    }

    pub fn page_url(&self, id: Uuid, scene: &str, query: &str) -> String {
        format!("{}/p/{id}/scene/{}{}{query}", self.base, percent_encoding::utf8_percent_encode(scene, percent_encoding::NON_ALPHANUMERIC), if query.is_empty() { "" } else { "?" })
    }
}

/// The scene of a job, by the job or by the name of its project.
fn find(s: &Inner, page: &str) -> Option<(Uuid, Arc<Scene>)> {
    let all = s.scenes.lock().unwrap();
    let id = Uuid::parse_str(page).ok();
    id.and_then(|i| all.get(&i).map(|x| (i, x.clone()))).or_else(|| all.iter().find(|(_, x)| !x.project.is_empty() && x.project == page).map(|(i, x)| (*i, x.clone())))
}

fn missing() -> Response {
    (StatusCode::NOT_FOUND, "Not found").into_response()
}

async fn page(State(s): State<Arc<Inner>>, Path((page, _scene)): Path<(String, String)>) -> Response {
    let Some((_, x)) = find(&s, &page) else { return missing() };
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], x.html.replace(FILES, &format!("/p/{page}/files/"))).into_response()
}

fn send(name: &str, bytes: Bytes, headers: &HeaderMap) -> Response {
    let ty = files::mime(name);
    // A video on the page is moved to a time by asking for a part of its file.
    if let Some((a, b)) = headers.get(header::RANGE).and_then(|v| v.to_str().ok()).and_then(|h| files::byte_range(h, bytes.len())) {
        let range = format!("bytes {a}-{b}/{}", bytes.len());
        return (StatusCode::PARTIAL_CONTENT, [(header::CONTENT_TYPE, ty), (header::ACCEPT_RANGES, "bytes"), (header::CONTENT_RANGE, &range)], bytes.slice(a..=b)).into_response();
    }
    ([(header::CONTENT_TYPE, ty), (header::ACCEPT_RANGES, "bytes")], bytes).into_response()
}

async fn file(State(s): State<Arc<Inner>>, Path((page, path)): Path<(String, String)>, headers: HeaderMap) -> Response {
    let Some((_, x)) = find(&s, &page).filter(|_| files::safe(&path).is_some()) else { return missing() };
    let kept = x.files.lock().unwrap().entry(path.clone()).or_default().clone();
    // Several browsers ask for the same file at once; it is fetched once.
    match kept.get_or_try_init(|| x.host.file(&path)).await {
        Ok(b) => send(&path, b.clone(), &headers),
        Err(_) => missing(),
    }
}

/// The path as the page asked for it, without what comes after `?`, which only the script itself reads.
async fn shared(State(s): State<Arc<Inner>>, uri: axum::http::Uri, headers: HeaderMap) -> Response {
    let path = percent_encoding::percent_decode_str(uri.path()).decode_utf8_lossy().into_owned();
    let host = s.scenes.lock().unwrap().values().find(|x| x.shared.iter().any(|p| p.len() > 1 && path.starts_with(p.as_str()))).map(|x| x.host.clone());
    let (Some(host), Some(rel)) = (host, files::safe(path.trim_start_matches('/'))) else { return missing() };
    let kept = {
        let mut all = s.shared.lock().unwrap();
        all.retain(|_, (t, _)| t.elapsed() < SHARED_KEPT);
        all.entry(path.clone()).or_insert_with(|| (Instant::now(), Kept::default())).1.clone()
    };
    match kept.get_or_try_init(|| host.shared(rel)).await {
        Ok(b) => send(&path, b.clone(), &headers),
        Err(_) => missing(),
    }
}

// -------------------------------------------------------------------------------------------------------------
// The encoder

type Answer = Result<Response, (StatusCode, Json<Value>)>;

fn no(code: StatusCode, why: impl std::fmt::Display) -> (StatusCode, Json<Value>) {
    (code, Json(json!({ "error": why.to_string() })))
}

fn allowed(s: &Inner, h: &HeaderMap) -> Result<(), (StatusCode, Json<Value>)> {
    let ok = h.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")) == Some(s.key.as_str());
    if ok { Ok(()) } else { Err(no(StatusCode::UNAUTHORIZED, "This is only for EngineX itself.")) }
}

fn scene(s: &Inner, id: &str) -> Result<Arc<Scene>, (StatusCode, Json<Value>)> {
    find(s, id).map(|x| x.1).ok_or_else(|| no(StatusCode::NOT_FOUND, "There is no such scene."))
}

async fn start(State(s): State<Arc<Inner>>, h: HeaderMap, Json(b): Json<Value>) -> Answer {
    allowed(&s, &h)?;
    let id = b["scene"].as_str().unwrap_or_default();
    let x = scene(&s, id)?;
    let num = |k: &str| b[k].as_u64().filter(|n| *n > 0).map(|n| n as u32).ok_or_else(|| no(StatusCode::BAD_REQUEST, format!("{k} is missing")));
    let set = Settings { width: num("width")?, height: num("height")?, fps: num("fps")?, crf: num("crf")?.clamp(14, 28), preset: b["preset"].as_str().unwrap_or("medium").to_string() };
    if set.width % 2 != 0 || set.height % 2 != 0 {
        return Err(no(StatusCode::BAD_REQUEST, "width and height must be even."));
    }
    let encoder = s.ffmpeg.encode(&set, &x.work.join("video.mp4")).map_err(|e| no(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    *x.encode.lock().await = Some(Encode { encoder, fps: f64::from(set.fps), frames: u64::from(num("frames")?), next: 0, early: BTreeMap::new() });
    Ok(Json(json!({ "jobId": id })).into_response())
}

async fn chunk(State(s): State<Arc<Inner>>, Path(id): Path<String>, Query(q): Query<HashMap<String, u32>>, h: HeaderMap, body: Bytes) -> Answer {
    allowed(&s, &h)?;
    let x = scene(&s, &id)?;
    let index = *q.get("index").ok_or_else(|| no(StatusCode::BAD_REQUEST, "index is missing"))?;
    let broken = |e: std::io::Error| no(StatusCode::BAD_REQUEST, format!("the piece could not be kept: {e}"));
    let path = x.work.join(format!("{index:06}.jpgs"));
    tokio::fs::write(&path, &body).await.map_err(broken)?;
    let mut at = x.encode.lock().await;
    let e = at.as_mut().ok_or_else(|| no(StatusCode::NOT_FOUND, "There is no such scene."))?;
    if index < e.next || e.early.contains_key(&index) {
        return Err(no(StatusCode::CONFLICT, "This piece was already received."));
    }
    e.early.insert(index, path);
    x.pieces.fetch_add(1, Ordering::Relaxed);
    while let Some(p) = e.early.remove(&e.next) {
        let bytes = tokio::fs::read(&p).await.map_err(broken)?;
        let input = e.encoder.input.as_mut().ok_or_else(|| no(StatusCode::CONFLICT, "The scene is finished."))?;
        if input.write_all(&bytes).await.is_err() {
            let why = e.encoder.finish().await.err().map_or_else(|| "ffmpeg stopped".into(), |e| e.to_string());
            return Err(no(StatusCode::BAD_REQUEST, why));
        }
        let _ = tokio::fs::remove_file(&p).await;
        e.next += 1;
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn finish(State(s): State<Arc<Inner>>, Path(id): Path<String>, h: HeaderMap, Json(b): Json<Value>) -> Answer {
    allowed(&s, &h)?;
    let x = scene(&s, &id)?;
    let mut e = x.encode.lock().await.take().ok_or_else(|| no(StatusCode::NOT_FOUND, "There is no such scene."))?;
    let bad = |e: anyhow::Error| no(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"));
    if b["chunks"].as_u64() != Some(u64::from(e.next)) {
        return Err(no(StatusCode::CONFLICT, "Some pieces of the picture are missing."));
    }
    let frames = e.encoder.finish().await.map_err(bad)?;
    if frames != e.frames {
        return Err(no(StatusCode::UNPROCESSABLE_ENTITY, format!("ffmpeg encoded {frames} frames, expected {}.", e.frames)));
    }
    let (made, seconds) = (x.work.join("video.mp4"), frames as f64 / e.fps);
    let done = match &x.sound {
        Some(wav) => {
            let both = x.work.join("both.mp4");
            let n = s.ffmpeg.join(&[made], Some((wav, seconds)), &x.work, &both).await.map_err(bad)?;
            if n != frames {
                return Err(no(StatusCode::INTERNAL_SERVER_ERROR, "Adding the sound changed the length of the scene."));
            }
            both
        }
        None => made,
    };
    let kept = async {
        tokio::fs::rename(&done, &x.out).await?;
        tokio::fs::metadata(&x.out).await
    };
    let bytes = kept.await.map_err(|e| bad(e.into()))?.len();
    Ok(Json(json!({ "frames": frames, "seconds": (seconds * 1000.0).round() / 1000.0, "bytes": bytes })).into_response())
}

async fn abort(State(s): State<Arc<Inner>>, Path(id): Path<String>, h: HeaderMap) -> Answer {
    allowed(&s, &h)?;
    if let Some((_, x)) = find(&s, &id) {
        x.encode.lock().await.take();
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}
