//! Where the files of a job come from and where the finished ones go: a server that sent the job, or a folder on this
//! computer (`enginex render`). A job from a server can never read a file of this computer.

use crate::files;
use crate::server::Server;
use anyhow::{bail, Context, Result};
use axum::body::Bytes;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

#[derive(Clone)]
pub enum Host {
    Server(Server, Uuid),
    /// `told` is the last line that was shown; None shows nothing.
    Folder { root: PathBuf, told: Option<Arc<Mutex<String>>> },
}

fn link(url: &str) -> Result<&str> {
    // A computer that is told to open an address of its own network would look there for somebody else.
    let near = url.starts_with("http://127.0.0.1:") || url.starts_with("http://localhost:");
    if url.starts_with("https://") || (near && cfg!(debug_assertions)) { Ok(url) } else { bail!("a link of the job is not https") }
}

impl Host {
    pub fn folder(root: PathBuf) -> Host {
        Host::Folder { root, told: Some(Arc::default()) }
    }

    /// The same without the lines about how far it is.
    pub fn quiet(self) -> Host {
        match self {
            Host::Folder { root, .. } => Host::Folder { root, told: None },
            other => other,
        }
    }

    fn here(root: &Path, path: &str) -> Result<PathBuf> {
        Ok(root.join(files::safe(path).with_context(|| format!("{path} is not a file beside the video's file"))?))
    }

    /// A file that a page asks for.
    pub async fn file(&self, path: &str) -> Result<Bytes> {
        match self {
            Host::Server(s, id) => s.file(*id, path).await,
            Host::Folder { root, .. } => Ok(tokio::fs::read(Self::here(root, path)?).await?.into()),
        }
    }

    /// A file that all pages of the server share, such as a script library.
    pub async fn shared(&self, path: &str) -> Result<Bytes> {
        match self {
            Host::Server(s, _) => s.shared(path).await,
            Host::Folder { .. } => bail!("a folder has no shared files"),
        }
    }

    pub async fn read(&self, url: &str) -> Result<Vec<u8>> {
        match self {
            Host::Server(s, _) if url.starts_with('/') => Ok(s.shared(&url[1..]).await?.to_vec()),
            Host::Server(s, _) => Ok(s.link(link(url)?).await?.to_vec()),
            Host::Folder { root, .. } => tokio::fs::read(Self::here(root, url)?).await.with_context(|| format!("the file {url}")),
        }
    }

    pub async fn read_to(&self, url: &str, out: &Path) -> Result<()> {
        match self {
            Host::Server(s, _) => s.link_to(link(url)?, out).await,
            Host::Folder { root, .. } => tokio::fs::copy(Self::here(root, url)?, out).await.map(|_| ()).with_context(|| format!("the file {url}")),
        }
    }

    /// `to` is a link that takes the file, or the name of the file on this computer.
    pub async fn put(&self, file: &Path, to: &str, kind: &str) -> Result<u64> {
        match self {
            Host::Server(s, _) => s.upload(link(to)?, file, kind).await,
            Host::Folder { .. } => tokio::fs::copy(file, to).await.with_context(|| format!("{to} could not be written")),
        }
    }

    pub async fn progress(&self, part: f64, words: &str) {
        match self {
            Host::Server(s, id) => {
                crate::view::part(*id, part);
                s.progress(*id, part, words).await;
            }
            Host::Folder { told: None, .. } => {}
            Host::Folder { told: Some(told), .. } => {
                let line = format!("  {:>3} % {words}", (part * 100.0).round());
                if std::mem::replace(&mut *told.lock().unwrap(), line.clone()) != line {
                    println!("{line}");
                }
            }
        }
    }
}
