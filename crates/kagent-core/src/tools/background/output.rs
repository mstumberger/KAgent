//! The output of a background task on its way into its file: whole lines through the redactor (token-guard.md section 3), so a secret
//! that two reads of the pipe cut in half is still seen whole.

use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt};

use super::Task;
use crate::tool::Redactor;

/// A line without an end is written after this much silence (a progress text, a prompt).
const SILENCE: Duration = Duration::from_millis(400);
/// More than this without a line end is written in parts; `KEPT` bytes stay behind for the next one.
const LONG: usize = 64 * 1024;
const KEPT: usize = 4096;

/// Read the output of the pipe into the file until the command's side of it closes.
pub(super) fn copy<P: AsyncRead + Unpin + Send + 'static>(task: Arc<Task>, pipe: Option<P>, redact: Option<Redactor>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let Some(mut pipe) = pipe else { return };
        let mut buf = vec![0u8; 16 * 1024];
        let mut held: Vec<u8> = Vec::new();
        loop {
            let read = match tokio::time::timeout(SILENCE, pipe.read(&mut buf)).await {
                Ok(Ok(0)) | Ok(Err(_)) => break,
                Ok(Ok(n)) => n,
                Err(_) if held.is_empty() => match pipe.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                },
                Err(_) => {
                    if write(&task, std::mem::take(&mut held), redact.as_ref()).await.is_err() {
                        return;
                    }
                    continue;
                }
            };
            held.extend_from_slice(&buf[..read]);
            let whole = match held.iter().rposition(|b| *b == b'\n') {
                Some(i) => i + 1,
                None if held.len() > LONG => held.len() - KEPT,
                None => continue,
            };
            let rest = held.split_off(whole);
            if write(&task, std::mem::replace(&mut held, rest), redact.as_ref()).await.is_err() {
                return;
            }
        }
        let _ = write(&task, held, redact.as_ref()).await;
    })
}

async fn write(task: &Task, bytes: Vec<u8>, redact: Option<&Redactor>) -> std::io::Result<()> {
    if bytes.is_empty() {
        return Ok(());
    }
    if let Some(redact) = redact {
        // The bytes as they came when nothing in them is a secret: the output need not be text.
        let text = String::from_utf8_lossy(&bytes);
        let masked = redact(&text);
        if masked != text {
            return task.append(masked.as_bytes()).await;
        }
    }
    task.append(&bytes).await
}
