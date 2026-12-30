//! Gets ffmpeg from somebody who publishes it, for a computer that has none. EngineX comes without ffmpeg, because
//! whoever hands out a copy also has to hand out the source of everything in it (docs/FFMPEG.md).

use crate::download;
use anyhow::{bail, ensure, Context, Result};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const PROGRAM: &str = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };

/// What the person can do when EngineX cannot get one.
pub const BY_HAND: &str = if cfg!(target_os = "macos") {
    "You can also install ffmpeg yourself with the command \"brew install ffmpeg\", and then open EngineX again"
} else {
    "You can also install ffmpeg on this computer yourself, and then open EngineX again"
};

/// One fixed file. Another file at the same address has another sum, and is never unpacked or started.
pub struct Download {
    url: &'static str,
    /// SHA-256 of the file as it is at `url`.
    sum: &'static str,
    version: &'static str,
    /// Who built it.
    publisher: &'static str,
    source: &'static str,
}

// All of them are under the GPL version 3. None was built with --enable-nonfree, because nobody may pass such a copy on.
const WINDOWS: Download = Download {
    url: "https://github.com/eugeneware/ffmpeg-static/releases/download/b6.1.1/ffmpeg-win32-x64.gz",
    sum: "8883a3dffbd0a16cf4ef95206ea05283f78908dbfb118f73c83f4951dcc06d77",
    version: "6.1.1",
    publisher: "gyan.dev",
    source: "https://github.com/FFmpeg/FFmpeg/commit/e38092ef93 and https://www.gyan.dev/ffmpeg/builds/",
};
const LINUX_X64: Download = Download {
    url: "https://github.com/eugeneware/ffmpeg-static/releases/download/b6.1.1/ffmpeg-linux-x64.gz",
    sum: "bfe8a8fc511530457b528c48d77b5737527b504a3797a9bc4866aeca69c2dffa",
    version: "7.0.2",
    publisher: "johnvansickle.com",
    source: "https://ffmpeg.org/releases/ffmpeg-7.0.2.tar.xz and https://johnvansickle.com/ffmpeg/",
};
const LINUX_ARM64: Download = Download {
    url: "https://github.com/eugeneware/ffmpeg-static/releases/download/b6.1.1/ffmpeg-linux-arm64.gz",
    sum: "754a678672298bc68156adff58aa7385a592c2b30b1d0ae8750c45c915c4bac0",
    ..LINUX_X64
};
const MAC_X64: Download = Download {
    url: "https://github.com/eugeneware/ffmpeg-static/releases/download/b6.1.1/ffmpeg-darwin-x64.gz",
    sum: "929b375c1182d956c51f7ac25e0b2b0411fb01f6f407aa15c9758efeb4242106",
    version: "8.0",
    publisher: "evermeet.cx",
    source: "https://ffmpeg.org/releases/ffmpeg-8.0.tar.xz and https://evermeet.cx/ffmpeg/",
};
/// Not the one beside the others: that one was built with --enable-nonfree.
const MAC_ARM64: Download = Download {
    url: "https://ffmpeg.martin-riedl.de/download/macos/arm64/1795207104_9.1/ffmpeg.zip",
    sum: "1f66e9a690a7f1c9e60b012379f8869c11818d1797f45b21dbb2f2564ba61ae1",
    version: "9.1",
    publisher: "martin-riedl.de",
    source: "https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz and https://git.martin-riedl.de/ffmpeg/build-script",
};

fn download_for(system: &str, processor: &str) -> Option<&'static Download> {
    Some(match (system, processor) {
        // Windows on ARM runs it too.
        ("windows", _) => &WINDOWS,
        ("macos", "aarch64") => &MAC_ARM64,
        ("macos", _) => &MAC_X64,
        ("linux", "x86_64") => &LINUX_X64,
        ("linux", "aarch64") => &LINUX_ARM64,
        _ => return None,
    })
}

/// Where the one that EngineX got is kept.
pub fn kept(folder: &Path) -> PathBuf {
    folder.join("ffmpeg").join(PROGRAM)
}

/// Gets the one for this computer, and gives its path.
pub async fn get(folder: &Path) -> Result<PathBuf> {
    let d = download_for(std::env::consts::OS, std::env::consts::ARCH)
        .context("EngineX needs ffmpeg with x264, and it knows no download for this system. Install ffmpeg on this computer and open EngineX again")?;
    println!("EngineX needs ffmpeg to make video files, so it is now getting version {} from {}. ffmpeg is free software under the \
        GNU General Public License version 3, and this happens only once.", d.version, d.publisher);
    match fetch(d, folder).await {
        Ok(()) => Ok(kept(folder)),
        Err(e) => bail!("EngineX could not get ffmpeg from {}. {} {BY_HAND}.", d.publisher, why(&e)),
    }
}

/// What went wrong and what to do about it, in words for the person at the computer.
fn why(e: &anyhow::Error) -> String {
    match (e.downcast_ref::<reqwest::Error>(), e.downcast_ref::<std::io::Error>()) {
        (Some(e), _) => match e.status() {
            Some(s) => format!("The website answered with the error {}, so please try again later.", s.as_u16()),
            None => "Check your internet connection and open EngineX again.".into(),
        },
        (_, Some(e)) => format!("The file could not be saved ({e}). Check that the disk has 200 MB of free space and open EngineX again."),
        _ => format!("{e}."),
    }
}

async fn fetch(d: &'static Download, folder: &Path) -> Result<()> {
    // Everything is made beside its place and moved there at the end, so a download that stopped is never used.
    let home = folder.join("ffmpeg");
    let new = home.with_extension("new");
    let _ = tokio::fs::remove_dir_all(&new).await;
    tokio::fs::create_dir_all(&new).await?;
    let done = async {
        let packed = new.join("packed");
        download::save(&download::client()?, d.url, &packed, "ffmpeg").await?;
        let to = new.clone();
        tokio::task::spawn_blocking(move || unpack(d, &packed, &to)).await??;
        let _ = tokio::fs::remove_dir_all(&home).await;
        // A virus scanner may look at the new program for a moment, and Windows does not move it meanwhile.
        for _ in 0..20 {
            if tokio::fs::rename(&new, &home).await.is_ok() {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        Ok(tokio::fs::rename(&new, &home).await?)
    }
    .await;
    if done.is_err() {
        let _ = tokio::fs::remove_dir_all(&new).await;
    }
    done
}

/// Checks the sum of `packed`, and only then takes the program out of it. A note beside it says what it is.
fn unpack(d: &Download, packed: &Path, to: &Path) -> Result<()> {
    ensure!(sum_of(packed)? == d.sum, "The file that arrived is not the one that EngineX expects, so EngineX deleted it");
    let program = to.join(PROGRAM);
    let file = std::fs::File::open(packed)?;
    let mut out = std::fs::File::create(&program)?;
    if d.url.ends_with(".zip") {
        std::io::copy(&mut zip::ZipArchive::new(file)?.by_name("ffmpeg")?, &mut out)?;
    } else {
        std::io::copy(&mut flate2::read::GzDecoder::new(std::io::BufReader::new(file)), &mut out)?;
    }
    drop(out);
    #[cfg(unix)]
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
    std::fs::remove_file(packed)?;
    std::fs::write(to.join("ABOUT.txt"), note(d))?;
    Ok(())
}

fn note(d: &Download) -> String {
    format!("EngineX got this copy of ffmpeg from its publisher, because it found no suitable one on this computer.\n\
        ffmpeg is a separate program that EngineX starts. You may delete it, or put another ffmpeg with x264 in its place.\n\n\
        Version:   {}\nPublisher: {}\nAddress:   {}\nSHA-256:   {}\n\
        Licence:   GNU General Public License version 3, https://www.gnu.org/licenses/gpl-3.0.html\nSource:    {}\n",
        d.version, d.publisher, d.url, d.sum, d.source)
}

fn sum_of(file: &Path) -> Result<String> {
    use std::io::Read;
    let (mut file, mut sum, mut part) = (std::fs::File::open(file)?, ring::digest::Context::new(&ring::digest::SHA256), vec![0; 1 << 16]);
    loop {
        match file.read(&mut part)? {
            0 => return Ok(sum.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect()),
            n => sum.update(&part[..n]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Folder {
            let f = std::env::temp_dir().join(format!("enginex-test-{}", uuid::Uuid::new_v4().simple()));
            std::fs::create_dir_all(&f).unwrap();
            Folder(f)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn gzip(what: &[u8]) -> Vec<u8> {
        let mut z = flate2::write::GzEncoder::new(vec![], flate2::Compression::default());
        z.write_all(what).unwrap();
        z.finish().unwrap()
    }

    /// A download from a server in this program, which has `file` at every address.
    async fn served(file: Vec<u8>, name: &str, sum: Option<&str>) -> &'static Download {
        let sum = sum.map_or_else(|| ring::digest::digest(&ring::digest::SHA256, &file).as_ref().iter().map(|b| format!("{b:02x}")).collect(), str::to_string);
        let door = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/{name}", door.local_addr().unwrap());
        let app = axum::Router::new().fallback(move || std::future::ready(file.clone()));
        tokio::spawn(async move { axum::serve(door, app).await });
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        Box::leak(Box::new(Download { url: url.leak(), sum: sum.leak(), ..WINDOWS }))
    }

    #[test]
    fn every_system_gets_its_own_file() {
        let name = |s, p| download_for(s, p).map(|d| d.url.rsplit_once('/').unwrap().1);
        assert_eq!(name("windows", "x86_64"), Some("ffmpeg-win32-x64.gz"));
        assert_eq!(name("windows", "aarch64"), Some("ffmpeg-win32-x64.gz"));
        assert_eq!(name("linux", "x86_64"), Some("ffmpeg-linux-x64.gz"));
        assert_eq!(name("linux", "aarch64"), Some("ffmpeg-linux-arm64.gz"));
        assert_eq!(name("macos", "x86_64"), Some("ffmpeg-darwin-x64.gz"));
        assert!(download_for("macos", "aarch64").unwrap().url.starts_with("https://ffmpeg.martin-riedl.de/download/macos/arm64/"));
        assert_eq!(name("linux", "riscv64"), None);
        for d in [&WINDOWS, &LINUX_X64, &LINUX_ARM64, &MAC_X64, &MAC_ARM64] {
            assert!(d.url.starts_with("https://") && d.sum.len() == 64 && d.sum.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')), "{}", d.url);
        }
    }

    #[tokio::test]
    async fn the_right_file_is_unpacked_with_a_note() {
        let f = Folder::new();
        fetch(served(gzip(b"a program"), "ffmpeg.gz", None).await, &f.0).await.unwrap();
        assert_eq!(std::fs::read(kept(&f.0)).unwrap(), b"a program");
        let note = std::fs::read_to_string(f.0.join("ffmpeg/ABOUT.txt")).unwrap();
        assert!(note.contains("gyan.dev") && note.contains("General Public License version 3") && note.contains("6.1.1"));
        assert_eq!(std::fs::read_dir(f.0.join("ffmpeg")).unwrap().count(), 2);
        assert_eq!(std::fs::read_dir(&f.0).unwrap().count(), 1);
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(kept(&f.0)).unwrap().permissions()) & 0o777, 0o755);

        // The one for Macs with Apple chips is a zip file.
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
        z.start_file("ffmpeg", zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b"another one").unwrap();
        let zip = z.finish().unwrap().into_inner();
        fetch(served(zip, "ffmpeg.zip", None).await, &f.0).await.unwrap();
        assert_eq!(std::fs::read(kept(&f.0)).unwrap(), b"another one");
    }

    #[tokio::test]
    async fn a_wrong_file_leaves_nothing_behind() {
        let f = Folder::new();
        let e = fetch(served(gzip(b"something else"), "ffmpeg.gz", Some(WINDOWS.sum)).await, &f.0).await.unwrap_err();
        assert!(e.to_string().contains("not the one that EngineX expects"), "{e}");
        assert_eq!(why(&e), "The file that arrived is not the one that EngineX expects, so EngineX deleted it.");
        assert_eq!(std::fs::read_dir(&f.0).unwrap().count(), 0);
        // A file that cannot be unpacked is no better.
        assert!(fetch(served(b"no gzip".to_vec(), "ffmpeg.gz", None).await, &f.0).await.is_err());
        assert_eq!(std::fs::read_dir(&f.0).unwrap().count(), 0);
        let nobody = Box::leak(Box::new(Download { url: "http://127.0.0.1:9/ffmpeg.gz", ..WINDOWS }));
        assert!(why(&fetch(nobody, &f.0).await.unwrap_err()).starts_with("Check your internet connection"));
        assert_eq!(std::fs::read_dir(&f.0).unwrap().count(), 0);
    }

    /// Gets about 140 MB, so it only runs when it is asked for: cargo test -- --ignored the_publishers
    #[tokio::test]
    #[ignore = "gets about 140 MB from the internet"]
    async fn the_publishers_still_have_the_same_files() {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let f = Folder::new();
        for d in [&MAC_ARM64, &MAC_X64, &WINDOWS, &LINUX_X64, &LINUX_ARM64] {
            let file = f.0.join("packed");
            download::save(&download::client().unwrap(), d.url, &file, d.url).await.unwrap();
            assert_eq!(sum_of(&file).unwrap(), d.sum, "{}", d.url);
        }
    }
}
