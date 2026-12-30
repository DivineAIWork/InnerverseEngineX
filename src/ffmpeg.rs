//! ffmpeg: H.264 in BT.709 colours with an index at the front, which every player and website takes.

use crate::machine::quietly;
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::AsyncReadExt;
use tokio::process::{Child, Command};

#[derive(Clone)]
pub struct Ffmpeg(PathBuf);

impl Ffmpeg {
    /// The one that came with EngineX, or else the computer's own.
    pub async fn find() -> Result<Ffmpeg> {
        let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
        let beside = crate::machine::beside(name).filter(|p| p.is_file());
        let path = std::env::var("ENGINEX_FFMPEG").ok().filter(|p| !p.is_empty()).map(PathBuf::from).or(beside).unwrap_or_else(|| name.into());
        let out = quietly(Command::new(&path).args(["-hide_banner", "-encoders"])).output().await;
        match out {
            Ok(o) if String::from_utf8_lossy(&o.stdout).contains("libx264") => Ok(Ffmpeg(path)),
            Ok(_) => bail!("The ffmpeg on this computer cannot make H.264 videos. Use the one that comes with EngineX."),
            Err(_) => bail!("EngineX needs ffmpeg, and it was not found. Install EngineX again, or install ffmpeg on this computer."),
        }
    }

    fn command(&self) -> Command {
        let mut c = Command::new(&self.0);
        c.args(["-hide_banner", "-loglevel", "error", "-nostats", "-progress", "pipe:1", "-y"]).kill_on_drop(true);
        quietly(&mut c);
        c
    }

    /// How many pictures it encodes in a second, with the usual settings.
    pub async fn speed(&self, (width, height): (u32, u32)) -> Result<f64> {
        const N: u32 = 60;
        let began = std::time::Instant::now();
        let child = self.command()
            .args(["-f", "lavfi", "-i", &format!("testsrc2=s={width}x{height}:r=30"), "-frames:v", &N.to_string(), "-pix_fmt", "yuv420p",
                "-c:v", "libx264", "-preset", "medium", "-crf", "18", "-f", "null", "-"])
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().context("ffmpeg could not be started")?;
        tokio::time::timeout(std::time::Duration::from_secs(30), ended(child)).await.context("the encoder is very slow")??;
        Ok(f64::from(N) / began.elapsed().as_secs_f64())
    }

    /// One scene: JPEG frames on its standard input, an H.264 file at `out`.
    pub fn encode(&self, s: &Settings, out: &Path) -> Result<Encoder> {
        let filter = format!(
            "scale={}:{}:in_color_matrix=bt601:out_color_matrix=bt709:in_range=full:out_range=tv:flags=accurate_rnd+full_chroma_int,format=yuv420p,\
             setparams=range=tv:colorspace=bt709:color_primaries=bt709:color_trc=bt709", s.width, s.height);
        let mut child = self.command()
            .args(["-f", "image2pipe", "-c:v", "mjpeg", "-framerate", &s.fps.to_string(), "-i", "-", "-vf", &filter,
                "-c:v", "libx264", "-profile:v", "high", "-preset", &s.preset, "-crf", &s.crf.to_string(), "-pix_fmt", "yuv420p",
                "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv",
                "-fps_mode", "passthrough", "-an", "-movflags", "+faststart"])
            .arg(out)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
            .spawn().context("ffmpeg could not be started")?;
        let input = child.stdin.take();
        Ok(Encoder { ending: Some(tokio::spawn(ended(child))), input })
    }

    /// Puts `videos` one after the other without touching a frame, with `sound` (cut or filled up to `seconds`).
    pub async fn join(&self, videos: &[PathBuf], sound: Option<(&Path, f64)>, work: &Path, out: &Path) -> Result<u64> {
        let list = work.join("list.txt");
        let lines: String = videos.iter().map(|v| format!("file '{}'\n", v.display().to_string().replace('\\', "/").replace('\'', "'\\''"))).collect();
        tokio::fs::write(&list, lines).await?;
        let mut c = self.command();
        c.args(["-f", "concat", "-safe", "0", "-i"]).arg(&list);
        match sound {
            Some((wav, seconds)) => {
                c.arg("-i").arg(wav).args(["-map", "0:v:0", "-map", "1:a:0", "-c:v", "copy", "-c:a", "aac", "-b:a", "192k", "-ar", "48000", "-ac", "2",
                    "-af", "apad", "-t", &format!("{seconds:.6}")]);
            }
            None => { c.args(["-map", "0:v:0", "-c", "copy"]); }
        }
        let child = c.args(["-movflags", "+faststart"]).arg(out).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
            .context("ffmpeg could not be started")?;
        ended(child).await
    }
}

pub struct Settings {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub crf: u32,
    pub preset: String,
}

pub struct Encoder {
    pub input: Option<tokio::process::ChildStdin>,
    ending: Option<tokio::task::JoinHandle<Result<u64>>>,
}

impl Encoder {
    /// No more frames: waits for the file and gives the number of frames in it.
    pub async fn finish(&mut self) -> Result<u64> {
        drop(self.input.take());
        self.ending.take().context("the encoder has finished already")?.await.context("the encoder stopped")?
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        if let Some(e) = self.ending.take() {
            e.abort(); // ends ffmpeg too (kill_on_drop)
        }
    }
}

/// Waits for ffmpeg. The last `frame=` it reports is how many frames the file has.
async fn ended(mut child: Child) -> Result<u64> {
    let (mut o, mut e) = (child.stdout.take().context("no output")?, child.stderr.take().context("no output")?);
    let (mut out, mut err) = (vec![], vec![]);
    let (_, _, status) = tokio::try_join!(o.read_to_end(&mut out), e.read_to_end(&mut err), child.wait())?;
    if !status.success() {
        let err = String::from_utf8_lossy(&err);
        bail!("ffmpeg: {}", err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("it stopped").chars().take(300).collect::<String>());
    }
    String::from_utf8_lossy(&out).lines().rev().find_map(|l| l.strip_prefix("frame=")?.trim().parse().ok()).context("ffmpeg did not say how many frames it wrote")
}
