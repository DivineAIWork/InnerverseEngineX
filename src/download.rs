//! Large files from the internet, with a line in the window that shows how far they are.

use anyhow::Result;
use futures_util::StreamExt;
use std::io::{IsTerminal, Write};
use std::path::Path;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

pub fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().connect_timeout(Duration::from_secs(20)).read_timeout(Duration::from_secs(60)).build()?)
}

/// Saves what is at `url` as `file`. `name` is for the window.
pub async fn save(http: &reqwest::Client, url: &str, file: &Path, name: &str) -> Result<()> {
    let answer = http.get(url).send().await?.error_for_status()?;
    let mut far = Far::new(name, answer.content_length());
    let mut out = tokio::fs::File::create(file).await?;
    let mut parts = answer.bytes_stream();
    while let Some(b) = parts.next().await {
        let b = b?;
        out.write_all(&b).await?;
        far.more(b.len() as u64);
    }
    out.flush().await?;
    Ok(())
}

/// The line that shows how far a download is. A window has one line that changes. Anything else, such as a file that
/// keeps what EngineX says, gets a new line for every quarter.
struct Far<'a> {
    name: &'a str,
    size: Option<u64>,
    here: u64,
    told: Option<u64>,
    window: bool,
}

impl<'a> Far<'a> {
    fn new(name: &'a str, size: Option<u64>) -> Self {
        let mut far = Far { name, size: size.filter(|s| *s > 0), here: 0, told: None, window: std::io::stdout().is_terminal() };
        far.more(0);
        far
    }

    /// The next line, when there is something new to say.
    fn line(&mut self, bytes: u64) -> Option<String> {
        self.here += bytes;
        let step = if self.window { 1 } else { 25 };
        let (now, unit) = match self.size {
            Some(size) => ((self.here * 100 / size).min(100) / step * step, "%"),
            None => ((self.here >> 20) / step * step, "MB"),
        };
        (self.told != Some(now)).then(|| {
            self.told = Some(now);
            format!("  Downloading {}: {now} {unit}", self.name)
        })
    }

    fn more(&mut self, bytes: u64) {
        let line = self.line(bytes);
        crate::view::downloading(self.name, self.size.map(|size| (self.here * 100 / size).min(100)));
        let Some(line) = line else { return };
        if self.window {
            print!("\r{line}");
            let _ = std::io::stdout().flush();
        } else {
            println!("{line}");
        }
    }
}

impl Drop for Far<'_> {
    fn drop(&mut self) {
        if self.window {
            println!();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_changes_only_when_there_is_something_new() {
        let mut far = Far { name: "it", size: Some(1000), here: 0, told: None, window: true };
        assert_eq!(far.line(0).as_deref(), Some("  Downloading it: 0 %"));
        assert_eq!(far.line(9), None);
        assert_eq!(far.line(1).as_deref(), Some("  Downloading it: 1 %"));
        assert_eq!(far.line(990).as_deref(), Some("  Downloading it: 100 %"));
        let mut far = Far { name: "it", size: Some(1000), here: 0, told: Some(0), window: false };
        assert_eq!(far.line(249), None);
        assert_eq!(far.line(300).as_deref(), Some("  Downloading it: 50 %"));
        let mut far = Far { name: "it", size: None, here: 0, told: Some(0), window: true };
        assert_eq!(far.line(3 << 20).as_deref(), Some("  Downloading it: 3 MB"));
    }
}
