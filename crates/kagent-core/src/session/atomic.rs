//! A file written whole: a temporary file in the same folder, then a rename over the old one. Each write has a temporary file of
//! its own: two saves of one file at once (one temporary name for both) made one of them fail, and could rename the other's
//! file into place while it was still being written.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

pub async fn write_atomic(path: &Path, data: &[u8]) -> anyhow::Result<()> {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.{}.{}.tmp", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let written = match tokio::fs::write(&tmp, data).await {
        Ok(()) => tokio::fs::rename(&tmp, path).await,
        Err(e) => Err(e),
    };
    if written.is_err() {
        let _ = tokio::fs::remove_file(&tmp).await;
    }
    Ok(written?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two saves of one session at once (a turn saving its meta while the owner renames it, a worker's turn while the engine
    /// moves it): every save succeeds and a reader only ever finds a whole file.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn saves_of_one_file_at_once_all_succeed_and_a_reader_finds_a_whole_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.meta.json");
        write_atomic(&path, b"{\"writer\": -1}").await.unwrap();
        for _ in 0..400 {
            let mut set = tokio::task::JoinSet::new();
            for i in 0..8 {
                let p = path.clone();
                let text = serde_json::json!({ "writer": i, "pad": "x".repeat(1024) }).to_string();
                set.spawn(async move { write_atomic(&p, text.as_bytes()).await.map_err(|e| e.to_string()) });
                let p = path.clone();
                set.spawn(async move { serde_json::from_slice::<serde_json::Value>(&tokio::fs::read(&p).await.unwrap()).map(|_| ()).map_err(|e| format!("a half file: {e}")) });
            }
            while let Some(r) = set.join_next().await {
                r.unwrap().unwrap();
            }
        }
        let left: Vec<String> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
        assert_eq!(left, ["s.meta.json"], "no temporary file is left");
    }
}
