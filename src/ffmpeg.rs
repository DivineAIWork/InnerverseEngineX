//! ffmpeg: H.264 in BT.709 colours with an index at the front, which every player and website takes.

use crate::ffmpeg_get;
use crate::machine::quietly;
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, BufReader};
use tokio::process::{Child, Command};

#[derive(Clone)]
pub struct Ffmpeg(PathBuf);

impl Ffmpeg {
    /// The one that is on this computer, or else one that EngineX gets from its publisher and keeps in `folder`.
    pub async fn find(folder: &Path) -> Result<Ffmpeg> {
        let said = std::env::var("ENGINEX_FFMPEG").ok().filter(|p| !p.is_empty());
        // "download" is for trying this out on a computer that has ffmpeg.
        let wanted = said.as_deref() == Some("download");
        if let Some(path) = said.filter(|_| !wanted) {
            // Somebody chose this one, so EngineX does not quietly take another.
            return match works(path.as_ref()).await {
                true => Ok(Ffmpeg(path.into())),
                false => bail!("ENGINEX_FFMPEG names {path}, but that is not an ffmpeg that can make H.264 videos with x264. Correct it or remove it, and open EngineX again."),
            };
        }
        for place in places(folder, crate::machine::beside(ffmpeg_get::PROGRAM), wanted) {
            if works(&place).await {
                return Ok(Ffmpeg(place));
            }
        }
        let path = ffmpeg_get::get(folder).await?;
        if !works(&path).await {
            bail!("EngineX got ffmpeg, but it does not run on this computer. {}.", ffmpeg_get::BY_HAND);
        }
        crate::view::starting("");
        println!("ffmpeg is ready.");
        Ok(Ffmpeg(path))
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
        said(child).await?;
        self.count(out).await
    }

    /// How many frames the finished file has. Older versions of ffmpeg do not say it when they only copy the frames, so
    /// they are counted: `framecrc` writes a line for each one, and none of them is decoded.
    async fn count(&self, video: &Path) -> Result<u64> {
        let mut c = Command::new(&self.0);
        c.args(["-hide_banner", "-loglevel", "error", "-nostats", "-i"]).arg(video).args(["-map", "0:v:0", "-c", "copy", "-f", "framecrc", "-"]).kill_on_drop(true);
        let mut child = quietly(&mut c).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().context("ffmpeg could not be started")?;
        let (o, mut e) = (child.stdout.take().context("no output")?, child.stderr.take().context("no output")?);
        let mut err = vec![];
        let (frames, _, status) = tokio::try_join!(lines(o), e.read_to_end(&mut err), child.wait())?;
        good(status, &err)?;
        Ok(frames)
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

/// Where an ffmpeg may be, in the order in which they are tried. `wanted`: only the one that EngineX got itself.
fn places(folder: &Path, beside: Option<PathBuf>, wanted: bool) -> Vec<PathBuf> {
    let mut all = vec![];
    if !wanted {
        all.extend(beside.filter(|p| p.is_file()));
        all.push(ffmpeg_get::PROGRAM.into());
        // An app that was opened in the Finder does not have the folders of Homebrew on its PATH.
        if cfg!(target_os = "macos") {
            all.extend(["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg"].map(PathBuf::from));
        }
    }
    all.push(ffmpeg_get::kept(folder));
    all
}

/// It starts, and it has x264.
async fn works(path: &Path) -> bool {
    let out = quietly(Command::new(path).args(["-hide_banner", "-encoders"]).stdin(Stdio::null())).output().await;
    out.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("libx264"))
}

/// Waits for ffmpeg. The last `frame=` it reports is how many frames it encoded.
async fn ended(child: Child) -> Result<u64> {
    let out = said(child).await?;
    out.lines().rev().find_map(|l| l.strip_prefix("frame=")?.trim().parse().ok()).context("ffmpeg did not say how many frames it wrote")
}

/// Waits for ffmpeg and gives what it wrote on its standard output.
async fn said(mut child: Child) -> Result<String> {
    let (mut o, mut e) = (child.stdout.take().context("no output")?, child.stderr.take().context("no output")?);
    let (mut out, mut err) = (vec![], vec![]);
    let (_, _, status) = tokio::try_join!(o.read_to_end(&mut out), e.read_to_end(&mut err), child.wait())?;
    good(status, &err)?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

fn good(status: ExitStatus, err: &[u8]) -> Result<()> {
    if !status.success() {
        let err = String::from_utf8_lossy(err);
        bail!("ffmpeg: {}", err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("it stopped").chars().take(300).collect::<String>());
    }
    Ok(())
}

/// The lines of `framecrc` that stand for a frame. They are counted as they come, because a long video has very many.
async fn lines(from: impl AsyncRead + Unpin) -> std::io::Result<u64> {
    let (mut from, mut line, mut n) = (BufReader::new(from), vec![], 0);
    while from.read_until(b'\n', &mut line).await? > 0 {
        // The first lines start with # and tell about the file.
        n += u64::from(line[0].is_ascii_digit());
        line.clear();
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn every_frame_is_counted_and_nothing_else() {
        let head = "#software: Lavf60.16.100\n#tb 0: 1/15360\n#codec_id 0: h264\n";
        assert_eq!(lines(head.as_bytes()).await.unwrap(), 0);
        let all = head.to_string() + &"0,      -1024,          0,      512,     4711, 0x5d3a2a1f, S=1\r\n".repeat(20_000);
        assert_eq!(lines(all.as_bytes()).await.unwrap(), 20_000);
    }

    #[test]
    fn the_computer_comes_before_a_download() {
        let folder = Path::new("home");
        let kept = ffmpeg_get::kept(folder);
        // This file is there for certain, and it stands for one beside the program.
        let beside = std::env::current_exe().unwrap();
        let all = places(folder, Some(beside.clone()), false);
        assert_eq!(all[..2], [beside.clone(), ffmpeg_get::PROGRAM.into()]);
        assert_eq!(all.last(), Some(&kept));
        assert_eq!(all.contains(&"/opt/homebrew/bin/ffmpeg".into()), cfg!(target_os = "macos"));
        assert_eq!(places(folder, Some("is/not/there".into()), false)[0], Path::new(ffmpeg_get::PROGRAM));
        assert_eq!(places(folder, Some(beside), true), [kept]);
    }
}
