//! Minimal Chrome DevTools Protocol client over one websocket.
//!
//! One `Cdp` per websocket: the browser endpoint for target/context management, and one per page
//! (ws://.../devtools/page/<targetId>) so every tab has its own socket and big screenshot replies
//! never queue behind another tab's traffic. Events are ignored; only command replies are routed.

use anyhow::{anyhow, bail, Context, Result};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value>>>>>;

/// The longest a command may take. A check of a whole video can take minutes.
const REPLY_WAIT: Duration = Duration::from_secs(330);

pub struct Cdp {
    out: mpsc::UnboundedSender<Message>,
    pending: Pending,
    next: AtomicU64,
    /// The socket closed or the page crashed: nothing will answer any more.
    gone: Arc<AtomicBool>,
}

impl Cdp {
    pub async fn connect(url: &str) -> Result<Arc<Cdp>> {
        let (ws, _) = tokio_tungstenite::connect_async(url)
            .await
            .with_context(|| format!("could not open the DevTools socket {url}"))?;
        let (mut sink, mut stream) = ws.split();
        let (out, mut rx) = mpsc::unbounded_channel::<Message>();
        let pending: Pending = Arc::new(Mutex::new(HashMap::new()));

        tokio::spawn(async move {
            while let Some(m) = rx.recv().await {
                if sink.send(m).await.is_err() {
                    break;
                }
            }
        });
        let gone = Arc::new(AtomicBool::new(false));
        let (p, g) = (pending.clone(), gone.clone());
        tokio::spawn(async move {
            while let Some(msg) = stream.next().await {
                let text = match msg {
                    Ok(Message::Text(t)) => t,
                    Ok(Message::Close(_)) | Err(_) => break,
                    _ => continue,
                };
                let v: Value = match serde_json::from_str(text.as_str()) {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                // Linux stops a browser's process when memory runs out, and the socket stays open.
                if v["method"] == "Inspector.targetCrashed" { break; }
                let Some(id) = v.get("id").and_then(Value::as_u64) else { continue };
                let Some(tx) = p.lock().unwrap().remove(&id) else { continue };
                let r = match v.get("error") {
                    Some(e) => Err(anyhow!("CDP error: {e}")),
                    None => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
                };
                let _ = tx.send(r);
            }
            g.store(true, Ordering::SeqCst);
            for (_, tx) in p.lock().unwrap().drain() {
                let _ = tx.send(Err(anyhow!("the browser stopped")));
            }
        });
        Ok(Arc::new(Cdp { out, pending, next: AtomicU64::new(1), gone }))
    }

    pub async fn call(&self, method: &str, params: Value) -> Result<Value> {
        self.call_within(REPLY_WAIT, method, params).await
    }

    pub async fn call_within(&self, wait: Duration, method: &str, params: Value) -> Result<Value> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        let msg = json!({ "id": id, "method": method, "params": params }).to_string();
        // Asked after the insert: whoever sets `gone` empties `pending` right after it, so no command is left waiting.
        if self.gone.load(Ordering::SeqCst) || self.out.send(Message::Text(msg.into())).is_err() {
            self.pending.lock().unwrap().remove(&id);
            bail!("the DevTools socket is closed ({method})");
        }
        match tokio::time::timeout(wait, rx).await {
            Ok(r) => r.map_err(|_| anyhow!("no reply to {method}"))?.with_context(|| method.to_string()),
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                bail!("the browser did not answer {method} in {} seconds", wait.as_secs())
            }
        }
    }

    /// Runtime.evaluate with awaitPromise + returnByValue; turns a thrown exception into an error.
    pub async fn eval(&self, expr: &str) -> Result<Value> {
        let r = self
            .call("Runtime.evaluate", json!({ "expression": expr, "awaitPromise": true, "returnByValue": true }))
            .await?;
        if let Some(ex) = r.get("exceptionDetails") {
            let d = ex.pointer("/exception/description").and_then(Value::as_str)
                .or_else(|| ex.get("text").and_then(Value::as_str)).unwrap_or("exception");
            bail!("{}", d.lines().next().unwrap_or(d));
        }
        Ok(r.pointer("/result/value").cloned().unwrap_or(Value::Null))
    }
}
