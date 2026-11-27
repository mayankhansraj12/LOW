//! The stdio transport: one reader of stdin, one writer of stdout (package R1 refines it:
//! one task per request, with the operations of one session kept in order).

use crate::{Bridge, BridgeConfig};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

/// Lines waiting for stdout. Bounded, so a client that stops reading holds the host back
/// instead of growing its memory.
const OUT_QUEUE: usize = 256;

/// Serve the protocol on stdin and stdout until stdin closes or `shutdown` is answered,
/// then close every session. stdout carries only protocol lines; logs go to stderr.
pub async fn serve_stdio(cfg: BridgeConfig) -> anyhow::Result<()> {
    let (tx, mut rx) = mpsc::channel::<String>(OUT_QUEUE);
    let bridge = Bridge::start(cfg, tx);
    let writer = tokio::spawn(async move {
        let mut out = tokio::io::stdout();
        while let Some(mut line) = rx.recv().await {
            line.push('\n');
            if out.write_all(line.as_bytes()).await.is_err() || out.flush().await.is_err() {
                break;
            }
        }
    });
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        bridge.handle(&line).await;
        if bridge.is_shut_down() {
            break;
        }
    }
    if !bridge.is_shut_down() {
        bridge.shutdown().await;
    }
    drop(bridge);
    // The last replies are queued; give the writer a moment to flush them.
    let _ = tokio::time::timeout(Duration::from_millis(500), writer).await;
    Ok(())
}
