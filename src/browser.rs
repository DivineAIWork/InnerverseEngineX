//! The browser that draws: Microsoft Edge or Google Chrome when this computer has one. When it has neither, EngineX gets
//! "Chrome for Testing", the small one without windows that Google publishes for programs, and keeps it for the next time.

use anyhow::{Context, Result};
use futures_util::StreamExt;
use serde_json::Value;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;

const LIST: &str = "https://googlechromelabs.github.io/chrome-for-testing/last-known-good-versions-with-downloads.json";

/// The name that the list has for this system.
fn platform() -> Option<&'static str> {
    Some(match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", _) => "win64",
        ("macos", "aarch64") => "mac-arm64",
        ("macos", _) => "mac-x64",
        ("linux", "x86_64") => "linux64",
        ("linux", "aarch64") => "linux-arm64",
        _ => return None,
    })
}

fn program(folder: &Path, platform: &str) -> PathBuf {
    folder.join(format!("chrome-headless-shell-{platform}")).join(if cfg!(windows) { "chrome-headless-shell.exe" } else { "chrome-headless-shell" })
}

fn address(list: &Value, platform: &str) -> Option<String> {
    let all = list["channels"]["Stable"]["downloads"]["chrome-headless-shell"].as_array()?;
    all.iter().find(|d| d["platform"] == platform)?["url"].as_str().filter(|u| u.starts_with("https://storage.googleapis.com/chrome-for-testing-public/")).map(str::to_string)
}

/// The path of a browser that works here.
pub async fn ready(folder: &Path) -> Result<String> {
    // "download" is for trying this out on a computer that has a browser.
    let wanted = std::env::var("ENGINEX_BROWSER").is_ok_and(|v| v == "download");
    if !wanted {
        if let Ok(b) = crate::render::find_browser() {
            return Ok(b);
        }
    }
    const NONE: &str = "EngineX draws with Microsoft Edge or Google Chrome. Install one of them and open EngineX again";
    let platform = platform().context(NONE)?;
    let home = folder.join("browser");
    let there = program(&home, platform);
    if !there.is_file() {
        println!("This computer has no Edge or Chrome, so EngineX is getting a small browser from Google to draw with. This happens only once.");
        get(&home, platform).await.context(NONE)?;
    }
    Ok(there.display().to_string())
}

async fn get(home: &Path, platform: &str) -> Result<()> {
    let http = reqwest::Client::builder().connect_timeout(std::time::Duration::from_secs(20)).read_timeout(std::time::Duration::from_secs(60)).build()?;
    let list: Value = http.get(LIST).send().await?.error_for_status()?.json().await?;
    let url = address(&list, platform).context("Google has no browser for this system")?;
    // Everything is made beside its place and moved there at the end, so a download that stopped is never used.
    let new = home.with_extension("new");
    let _ = tokio::fs::remove_dir_all(&new).await;
    tokio::fs::create_dir_all(&new).await?;
    let packed = new.join("browser.zip");
    let mut file = tokio::fs::File::create(&packed).await?;
    let mut parts = http.get(&url).send().await?.error_for_status()?.bytes_stream();
    while let Some(b) = parts.next().await {
        file.write_all(&b?).await?;
    }
    file.flush().await?;
    drop(file);
    let to = new.clone();
    tokio::task::spawn_blocking(move || -> Result<()> {
        zip::ZipArchive::new(std::fs::File::open(&packed)?)?.extract(&to)?;
        Ok(std::fs::remove_file(&packed)?)
    })
    .await??;
    anyhow::ensure!(program(&new, platform).is_file(), "the browser did not arrive whole");
    let _ = tokio::fs::remove_dir_all(home).await;
    tokio::fs::rename(&new, home).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_download_from_google_is_taken() {
        let list = |url: &str| json!({ "channels": { "Stable": { "downloads": { "chrome-headless-shell": [{ "platform": "linux64", "url": url }] } } } });
        let good = "https://storage.googleapis.com/chrome-for-testing-public/1/linux64/chrome-headless-shell-linux64.zip";
        assert_eq!(address(&list(good), "linux64").as_deref(), Some(good));
        assert_eq!(address(&list(good), "win64"), None);
        assert_eq!(address(&list("https://evil.example/a.zip"), "linux64"), None);
    }
}
