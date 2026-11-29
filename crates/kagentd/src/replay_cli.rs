//! `kagentd replay <file>` (agent-loop.md G.5): what today's loop does with a recording, printed for use by hand. Reads the file only:
//! no model, no network, no daemon; every tool is a stub that answers what was recorded.

use kagent_core::protocol::TurnStatus;
use kagent_core::recording::Recording;
use kagent_core::replay::{replay, ReplayOptions};

/// The report of the recording in `path` and the exit code: 0 when the replay ends with an answer, 1 when the loop asked for more
/// answers than the recording has, or the file is not a recording.
pub async fn report(path: &str) -> (String, i32) {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) => return (format!("{path}: {e}\n"), 1),
    };
    let rec = match Recording::parse(&text) {
        Ok(rec) => rec,
        Err(e) => return (format!("{path}: {e}\n"), 1),
    };
    let report = replay(&rec, ReplayOptions::default()).await;
    let ok = !report.exhausted && report.status == TurnStatus::Completed;
    (report.render(), if ok { 0 } else { 1 })
}

/// `kagentd replay <file>`.
pub fn run(args: &[String]) -> ! {
    let Some(path) = args.first() else {
        eprintln!("usage: kagentd replay <recording.json>");
        std::process::exit(2);
    };
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let (text, code) = rt.block_on(report(path));
    print!("{text}");
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../kagent-core/tests/sessions");

    #[tokio::test]
    async fn a_recording_prints_what_the_loop_did_and_a_bad_file_exits_with_one() {
        let (text, code) = report(&format!("{FIXTURES}/reboot-from-a-question.json")).await;
        assert_eq!(code, 0, "{text}");
        assert!(text.contains("asked: system_power") && text.contains("call system_power -> Denied (asked, denied by the replay)") && text.contains("last answer: A reboot closes everything"), "{text}");
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("x.json");
        std::fs::write(&bad, "{\"nope\": 1}").unwrap();
        let (text, code) = report(bad.to_str().unwrap()).await;
        assert_eq!(code, 1);
        assert!(text.contains("not a recording"), "{text}");
        assert_eq!(report("/no/such/file").await.1, 1);
        // A recording with too few answers is exhausted: exit 1.
        let mut rec: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("{FIXTURES}/reboot-from-a-question.json")).unwrap()).unwrap();
        rec["steps"].as_array_mut().unwrap().truncate(1);
        std::fs::write(&bad, rec.to_string()).unwrap();
        let (text, code) = report(bad.to_str().unwrap()).await;
        assert_eq!(code, 1, "{text}");
        assert!(text.contains("more answers than the recording has"), "{text}");
    }
}
