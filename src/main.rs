//! EngineX turns web pages into videos on this computer.
//!
//!   enginex render video.json -o video.mp4     a video from pages in a folder
//!   enginex                                    shows numbers for the app that should use this computer, and then waits for its jobs
//!   enginex window                             the same as `enginex`, in a window of its own instead of the terminal
//!   enginex connect https://video.example      the same for a server that is known by its address, also from another computer
//!   enginex scan                               shows what this computer has and how fast it is (--json for programs)
//!   enginex disconnect                         forgets the server
//!
//!   --scenes 3       never more scenes than this at once (without it, as many as there is room for)
//!   --port 47815     where the server's website finds this computer (47810 to 47819 without it)
//!   --no-browser     does not open the server's page

mod browser;
mod cover;
mod door;
mod download;
mod ffmpeg;
mod ffmpeg_get;
mod files;
mod host;
mod inside;
mod load;
mod local;
mod machine;
mod render;
mod room;
mod scan;
mod server;
mod sound;
mod view;
mod work;

use anyhow::{bail, Context, Result};
use host::Host;
use serde_json::{json, Value};
use server::{Forgotten, Server};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use uuid::Uuid;

const HELP: &str = "EngineX processes videos on your own computer.

  enginex                                      shows the numbers that connect an app to this computer
  enginex window                               the same in a window of its own
  enginex render <video.json> -o <video.mp4>   processes the pages in a folder into a video
  enginex connect <address>                    connects to a server by its address
  enginex disconnect                           forgets the app or the server
  enginex scan                                 shows what this computer has and how fast it is
  enginex version

  --scenes <number>    the most scenes that are drawn at the same time
  --port <number>      where an app finds this computer
  --no-browser         does not open the page of the server";

enum Do {
    Connect(Option<String>),
    /// True: as JSON.
    Scan(bool),
    Render { file: PathBuf, out: PathBuf },
    Disconnect,
    Help,
}

struct Args {
    what: Do,
    port: Option<u16>,
    scenes: Option<usize>,
    browser: bool,
}

fn args(list: Vec<String>) -> Result<Args> {
    let (mut port, mut scenes, mut browser, mut json, mut out, mut words) = (None, None, true, false, None, vec![]);
    let mut it = list.into_iter();
    while let Some(k) = it.next() {
        let mut v = || it.next().with_context(|| format!("{k} needs a value"));
        match k.as_str() {
            "--port" => port = Some(v()?.parse().context("--port needs a number")?),
            "--scenes" => scenes = Some(v()?.parse::<usize>().context("--scenes needs a number")?.clamp(1, 24)),
            "--json" => json = true,
            "--no-browser" => browser = false,
            "-o" | "--out" => out = Some(PathBuf::from(v()?)),
            "-h" | "--help" => words.push("help".to_string()),
            "--version" => words.push("version".to_string()),
            _ if k.starts_with('-') => bail!("EngineX does not know {k}.\n\n{HELP}"),
            _ => words.push(k),
        }
    }
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let what = match words[..] {
        [] | ["window"] => Do::Connect(None),
        ["connect", address] => Do::Connect(Some(address.to_string())),
        ["render", file] => Do::Render { file: file.into(), out: out.unwrap_or_else(|| "video.mp4".into()) },
        ["scan"] => Do::Scan(json),
        ["disconnect"] => Do::Disconnect,
        ["help", ..] => Do::Help,
        ["version", ..] => {
            println!("{}", env!("CARGO_PKG_VERSION"));
            std::process::exit(0)
        }
        _ => bail!("EngineX does not know \"{}\".\n\n{HELP}", words.join(" ")),
    };
    Ok(Args { what, port, scenes, browser })
}

fn main() {
    let list: Vec<String> = std::env::args().skip(1).collect();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("a runtime");
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    // The drawing part is in the same file, so that there is one program to install.
    if list.first().is_some_and(|c| c == "draw") {
        if let Err(e) = rt.block_on(render::run(list[1..].to_vec())) {
            eprintln!("{e:#}");
            std::process::exit(1);
        }
        return;
    }
    let clicked = list.is_empty();
    // A Mac app is started without a word and without a terminal.
    let app = cfg!(target_os = "macos") && clicked && !std::io::IsTerminal::is_terminal(&std::io::stdout());
    if app || list.first().is_some_and(|c| c == "window") {
        rt.block_on(windowed(list));
        // Something that still waits, such as a download, must not keep EngineX open.
        rt.shutdown_background();
        return;
    }
    if let Err(e) = rt.block_on(start(list)) {
        println!("\n{e:#}\n");
        // The window of a program that was opened with a double click would close before anybody can read this.
        if clicked {
            println!("Press Enter to close this window.");
            let _ = std::io::stdin().read_line(&mut String::new());
        }
        std::process::exit(1);
    }
}

/// EngineX with its window. Closing the window ends it, and what went wrong is shown there too.
async fn windowed(list: Vec<String>) {
    let open_already = door::already().await;
    if open_already && view::to_front() {
        return;
    }
    machine::end_together();
    if let Err(e) = view::open(&machine::folder()).await {
        println!("{e:#}");
        return;
    }
    let work = async {
        let r = if open_already { Err(anyhow::anyhow!("EngineX is open on this computer already, without this window. Close that one and open EngineX again.")) } else { start(list).await };
        if let Err(e) = r {
            view::failed(&format!("{e:#}"));
            std::future::pending::<()>().await;
        }
    };
    // `start` says goodbye to the server first, which takes a moment.
    let closed = async {
        view::closed().await;
        tokio::time::sleep(Duration::from_secs(5)).await;
    };
    tokio::select! {
        _ = work => {}
        _ = closed => {}
    }
}

/// What a server says about itself in /enginex.json (docs/SERVER.md).
struct About {
    site: String,
    api: String,
    /// The page where a person types the code.
    connect: String,
}

fn address(a: &str) -> Result<String> {
    let a = a.trim().trim_end_matches('/');
    let near = |h: &str| a.strip_prefix(h).is_some_and(|rest| rest.is_empty() || rest.starts_with(':'));
    if a.starts_with("https://") || near("http://127.0.0.1") || near("http://localhost") {
        return Ok(a.to_string());
    }
    bail!("The address of the server has to start with https://.")
}

async fn about(site: &str) -> Result<About> {
    let site = address(site)?;
    let r = reqwest::Client::new().get(format!("{site}/enginex.json")).timeout(Duration::from_secs(20)).send().await
        .map_err(|e| e.without_url()).with_context(|| format!("{site} could not be reached. Check your internet connection and try it again"))?;
    // A server without the file answers at its own address.
    let v: Value = if r.status().is_success() { r.json().await.unwrap_or(Value::Null) } else { Value::Null };
    let text = |k: &str| v[k].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    Ok(About {
        api: address(&text("api").unwrap_or_else(|| site.clone()))?,
        connect: address(&text("connect").unwrap_or_else(|| site.clone()))?,
        site,
    })
}

async fn start(list: Vec<String>) -> Result<()> {
    let a = args(list)?;
    let folder = machine::folder();
    std::fs::create_dir_all(&folder).with_context(|| format!("The folder {} could not be made", folder.display()))?;
    let server = match a.what {
        Do::Help => {
            println!("{HELP}\n\nWithout --port, an app finds EngineX on the ports {} to {}.", door::PORTS.start(), door::PORTS.end());
            return Ok(());
        }
        Do::Disconnect => {
            let _ = std::fs::remove_file(folder.join("connection.json"));
            println!("This computer is not connected any more. EngineX shows new numbers the next time you open it.");
            return Ok(());
        }
        Do::Scan(json) => {
            let worker = ready(folder, false, a.scenes).await?;
            let specs = scan::specs(&worker, true).await;
            println!("\n{}", if json { serde_json::to_string_pretty(&specs)? } else { scan::told(&specs) });
            return Ok(());
        }
        Do::Render { file, out } => {
            let worker = ready(folder, false, a.scenes).await?;
            tokio::select! {
                r = local::render(&worker, &file, &out) => return r,
                _ = tokio::signal::ctrl_c() => bail!("Stopped."),
            }
        }
        Do::Connect(s) => s,
    };
    println!("EngineX {}", env!("CARGO_PKG_VERSION"));
    let named = match server {
        Some(s) => Some(about(&s).await?),
        None => None,
    };
    if door::already().await {
        bail!("EngineX is open on this computer already. You can use that window.");
    }
    let worker = ready(folder.clone(), true, a.scenes).await?;
    // The server gets this too, so that it can choose scenes that suit this computer.
    let specs = scan::specs(&worker, false).await;
    view::parts(&specs);
    let now: door::Shared = Arc::default();
    let Some(port) = door::open(now.clone(), a.port).await else { bail!("The ports 47810 to 47819 are all used by other programs. Close one of them, or choose another with --port.") };
    println!("EngineX draws as many scenes at once as this computer has room for. The port of EngineX is {port}.");

    let open: Arc<Mutex<Option<Server>>> = Arc::default();
    let work = async {
        loop {
            let server = match &named {
                Some(about) => {
                    let server = Server::new(&about.site, &about.api, &folder, specs.clone())?;
                    *now.lock().unwrap() = door::Now::of(&about.site);
                    if !server.connected() {
                        pair(&server, &now, about, a.browser).await;
                    }
                    server
                }
                None => match Server::kept(&folder) {
                    Some((site, api)) => {
                        let server = Server::new(&site, &api, &folder, specs.clone())?;
                        *now.lock().unwrap() = door::Now::of(&site);
                        server
                    }
                    None => meet(&now, &folder, &specs).await,
                },
            };
            now.lock().unwrap().connected = true;
            *open.lock().unwrap() = Some(server.clone());
            view::connected();
            println!("\nThis computer is connected. Leave this window open while your videos are processed.");
            serve(&worker, &server).await;
            server.forget();
            now.lock().unwrap().connected = false;
            println!("\nThis computer was disconnected.");
        }
    };
    let ended: Result<()> = tokio::select! {
        r = work => r,
        _ = asked_to_close() => Ok(()),
        _ = view::closed() => Ok(()),
    };
    ended?;
    println!("\nEngineX is closing.");
    let server = open.lock().unwrap().take();
    if let Some(server) = server.filter(Server::connected) {
        server.bye().await;
    }
    Ok(())
}

/// Shows numbers until an app has them, and connects this computer to the server of that app.
async fn meet(now: &door::Shared, folder: &std::path::Path, specs: &Value) -> Server {
    let mut why = "";
    loop {
        let mut asked = door::pairing(now);
        view::note(why);
        let Some(door::Asked { site, answer }) = asked.recv().await else { continue };
        view::note("The numbers are right. EngineX is connecting to the app.");
        let started = async {
            let about = about(&site).await?;
            let server = Server::new(&about.site, &about.api, folder, specs.clone())?;
            let (code, secret) = server.code().await?;
            anyhow::Ok((server, code, secret))
        };
        let (server, code, secret) = match started.await {
            Ok(x) => x,
            Err(e) => {
                println!("The app could not be connected: {e:#}.");
                why = "The app could not be reached. Check your internet connection and type the new numbers.";
                let _ = answer.send(Err("EngineX could not reach the server of this app. Check your internet connection and try it again.".into()));
                continue;
            }
        };
        let _ = answer.send(Ok(code.clone()));
        // The app gives this code to its server, with the sign-in of the person. That takes a moment and no more typing.
        let until = tokio::time::Instant::now() + Duration::from_secs(60);
        while tokio::time::Instant::now() < until {
            match server.wait(&code, &secret).await {
                Ok(Some(token)) => match server.keep(&token) {
                    Ok(()) => return server,
                    Err(e) => {
                        println!("The connection could not be saved: {e:#}");
                        break;
                    }
                },
                Err(e) if e.to_string().contains("(404)") => break,
                _ => tokio::time::sleep(Duration::from_secs(1)).await,
            }
        }
        why = "The app did not finish connecting. Type the new numbers to try it again.";
        println!("{why}");
    }
}

/// Everything that drawing needs. `alone`: no other EngineX uses the working folder.
async fn ready(folder: PathBuf, alone: bool, most: Option<usize>) -> Result<work::Worker> {
    machine::end_together();
    view::starting("");
    let ffmpeg = ffmpeg::Ffmpeg::find(&folder).await?;
    let browser = browser::ready(&folder).await?;
    work::tidy_up(&folder, alone).context("The working folder could not be made")?;
    let inside = inside::Inside::start(ffmpeg.clone()).await?;
    Ok(work::Worker { inside, ffmpeg, browser, folder, room: room::Room::open(most) })
}

async fn asked_to_close() {
    #[cfg(unix)]
    if let (Ok(mut t), Ok(mut h)) = (tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()), tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup())) {
        tokio::select! {
            _ = t.recv() => {}
            _ = h.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}

/// Shows a code until somebody has typed it on the server's page.
async fn pair(server: &Server, now: &door::Shared, about: &About, mut browser: bool) {
    let mut told = false;
    loop {
        let (code, secret) = match server.code().await {
            Ok(c) => c,
            Err(e) => {
                if !std::mem::replace(&mut told, true) {
                    println!("\nThe server gave no code yet: {e:#}. EngineX keeps trying.");
                }
                tokio::time::sleep(Duration::from_secs(10)).await;
                continue;
            }
        };
        told = false;
        now.lock().unwrap().code = Some(code.clone());
        view::pairing(&readable(&code).replace('-', ""));
        println!("\nTo connect this computer, open {} and check that it shows this code:\n\n        {}\n", about.connect, readable(&code));
        if std::mem::take(&mut browser) {
            machine::open_page(&about.connect);
        }
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            match server.wait(&code, &secret).await {
                Ok(None) => {}
                Ok(Some(token)) => {
                    now.lock().unwrap().code = None;
                    if let Err(e) = server.keep(&token) {
                        println!("The connection could not be saved: {e:#}");
                        break;
                    }
                    return;
                }
                // Too old, or the server was started again: the next code. Without an answer the same one is asked about again.
                Err(e) if e.to_string().contains("(404)") => break,
                Err(_) => {}
            }
        }
        now.lock().unwrap().code = None;
    }
}

/// Eight letters are easier to compare in two halves.
fn readable(code: &str) -> String {
    let code: String = code.chars().filter(char::is_ascii_alphanumeric).take(16).collect();
    if code.len() == 8 { format!("{}-{}", &code[..4], &code[4..]) } else { code }
}

/// Works until the server says that this computer is not connected any more.
async fn serve(worker: &work::Worker, server: &Server) {
    let (tell, mut ended) = mpsc::unbounded_channel::<Uuid>();
    let mut running: HashMap<Uuid, tokio::task::JoinHandle<()>> = HashMap::new();
    let mut offline = false;
    loop {
        let ids: Vec<Uuid> = running.keys().copied().collect();
        // One at a time, because each scene changes how much room is left. As soon as there is room again, or something
        // has ended, the server is asked once more.
        let free = worker.room.free(running.len());
        let more_room = async {
            while free || !worker.room.free(running.len()) {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        };
        let answer = tokio::select! {
            r = server.next(usize::from(free), &ids) => r,
            Some(id) = ended.recv() => { running.remove(&id); continue }
            _ = more_room => continue,
        };
        let v = match answer {
            Ok(v) => v,
            Err(e) if e.is::<Forgotten>() => break,
            Err(e) => {
                if !std::mem::replace(&mut offline, true) {
                    view::offline(true);
                    println!("The server does not answer: {e:#}. EngineX keeps trying.");
                }
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }
        };
        if std::mem::take(&mut offline) {
            view::offline(false);
            println!("The server answers again.");
        }
        for id in v["stop"].as_array().into_iter().flatten().filter_map(|x| x.as_str()?.parse::<Uuid>().ok()) {
            if let Some(t) = running.remove(&id) {
                t.abort();
                view::stopped(id);
                println!("  Stopped, because it is not needed any more.");
            }
        }
        for job in v["jobs"].as_array().into_iter().flatten().cloned() {
            let Some(id) = job["id"].as_str().and_then(|x| x.parse::<Uuid>().ok()) else { continue };
            let (w, server, tell) = (worker.clone(), server.clone(), tell.clone());
            running.insert(id, tokio::spawn(async move {
                // The name comes from the server and goes to a window, so only plain letters of it are shown.
                let name: String = job["name"].as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(60).collect();
                let what = match job["kind"].as_str() {
                    Some("video") => "The finished video".to_string(),
                    Some("stills") => format!("Pictures of scene {name}"),
                    _ => format!("Scene {name}"),
                };
                view::job(id, &what);
                println!("  {what}: started");
                let began = std::time::Instant::now();
                let ending = match w.run(id, &job, &Host::Server(server.clone(), id)).await {
                    Ok(r) => {
                        view::ended(id, true, began.elapsed().as_secs());
                        println!("  {what}: done in {:.0} seconds", began.elapsed().as_secs_f64());
                        json!({ "result": r })
                    }
                    Err(e) => {
                        view::ended(id, false, began.elapsed().as_secs());
                        println!("  {what}: not processed here ({e:#})");
                        json!({ "error": format!("{e:#}"), "scene": e.is::<work::BrokenScene>() })
                    }
                };
                server.done(id, &ending).await;
                let _ = tell.send(id);
            }));
        }
    }
    running.into_values().for_each(|t| t.abort());
    view::all_stopped();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_has_a_safe_address() {
        assert_eq!(address("https://video.example/").unwrap(), "https://video.example");
        assert!(address("http://localhost:3000").is_ok() && address("http://127.0.0.1:1").is_ok());
        for bad in ["http://video.example", "http://localhost.evil.example", "file:///etc/passwd", "video.example"] {
            assert!(address(bad).is_err(), "{bad}");
        }
    }
}
