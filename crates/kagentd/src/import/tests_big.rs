//! A transcript far larger than the memory the import may take (import.md section 4).

use std::io::Read;

/// A transcript that is never a file: `lines` lines of about 2 KB, produced as they are read.
struct Generated {
    left: usize,
    pending: Vec<u8>,
    n: usize,
}

impl Read for Generated {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pending.is_empty() {
            if self.left == 0 {
                return Ok(0);
            }
            self.left -= 1;
            self.n += 1;
            let role = if self.n.is_multiple_of(2) { "user" } else { "assistant" };
            self.pending = format!("{{\"type\":\"{role}\",\"message\":{{\"role\":\"{role}\",\"content\":[{{\"type\":\"text\",\"text\":\"{}\"}}]}},\"timestamp\":\"2026-11-10T09:00:00Z\",\"cwd\":\"/x\"}}\n", "w".repeat(2000)).into_bytes();
        }
        let n = buf.len().min(self.pending.len());
        buf[..n].copy_from_slice(&self.pending[..n]);
        self.pending.drain(..n);
        Ok(n)
    }
}

/// The peak resident memory of this process so far, in kilobytes.
fn peak_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status").unwrap().lines().find_map(|l| l.strip_prefix("VmHWM:")).and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok()).unwrap_or(0)
}

/// The peak of a process is the peak of all its threads, so the measurement runs in a process of its own: this test starts the test
/// binary again, for the one test below, and asks it to measure itself.
#[test]
fn a_transcript_of_200_mb_does_not_sit_in_memory() {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "import::tests_big::measure_in_a_process_of_its_own", "--nocapture", "--test-threads=1"])
        .env("KAGENT_MEASURE_IMPORT_MEMORY", "1")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
}

#[test]
fn measure_in_a_process_of_its_own() {
    use std::io::BufReader;
    if std::env::var_os("KAGENT_MEASURE_IMPORT_MEMORY").is_none() {
        return;
    }
    let before = peak_kb();
    let redact = |t: &str| super::redact::secrets(t);
    let mut builder = super::build::Builder::new(std::io::sink(), "claude", &redact, super::build::LIMITS);
    let mut pushed = 0usize;
    let source = Generated { left: 100_000, pending: Vec::new(), n: 0 };
    let summary = super::claude::parse_claude(BufReader::with_capacity(256 * 1024, source), &mut |e| {
        pushed += 1;
        builder.push(e).unwrap();
    });
    let built = builder.finish().unwrap();
    assert_eq!((summary.entries, pushed, summary.bad_lines), (100_000, 100_000, 0));
    assert!(built.messages > 0 && built.cut_messages > 0, "the cap of messages held: {built:?}");
    let grown = peak_kb().saturating_sub(before);
    assert!(grown < 64 * 1024, "the resident memory grew by {grown} kB reading about 200 MB");
}
