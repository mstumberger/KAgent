//! The Parquet reader stops at the row, byte and cell budgets (datasets.md section 8, security work): the daemon gives what is left as numbers
//! in argv, the script stops cleanly (exit 4, "budget rows" or "budget bytes"), the item keeps the first rows with a note, and the daemon's own
//! caps hold whatever the script says. The script's counting is tested with plain Python (no pyarrow); the real pyarrow run is the owner's.

use std::path::Path;

use serde_json::{json, Value};

use super::items::ItemState;
use super::prepare::Caps;
use super::tests_download::fx_bare;
use super::tests_prepare::{env, parquet_item, wait_ds, with_fake, with_fake_caps};
use crate::training::sandbox::Mechanism;

fn good(n: u32) -> String {
    json!({"i": format!("Write fn add_{n}(a: u32) -> u32 that adds {n} to its argument."), "s": format!("pub fn add_{n}(a: u32) -> u32 {{ a + {n} }}")}).to_string()
}

/// A reader that writes `rows` good rows, prints `last` and exits with `code`.
fn reader(dir: &Path, rows: u32, last: &str, code: i32) -> std::path::PathBuf {
    let program = dir.join("reader");
    let lines: Vec<String> = (1..=rows).map(|n| format!("'{}'", good(n))).collect();
    kagent_core::testkit::write_program(&program, format!("#!/bin/sh\nprintf '%s\\n' {} > \"$1/out.jsonl\"\necho '{last}'\nexit {code}\n", lines.join(" ")));
    program
}

#[tokio::test]
async fn the_reader_gets_the_budgets_that_are_left_as_numbers() {
    let f = fx_bare(Some(500_000)).await;
    env(&f, true);
    let d = tempfile::tempdir().unwrap();
    let (ds, jobs) = with_fake(&f, reader(d.path(), 3, "", 0));
    let key = parquet_item(&ds).await;
    wait_ds(&ds, &key, ItemState::Ready).await;
    let job = jobs.lock().unwrap()[0].clone();
    assert_eq!(job.argv[job.argv.len() - 3..], ["200000".to_string(), (1u64 << 30).to_string(), (256 * 1024).to_string()], "rows, bytes and the cell budget");
}

#[tokio::test]
async fn a_reader_stopped_at_a_budget_gives_the_first_rows_and_a_note() {
    for (last, budget) in [("budget rows", "the row budget"), ("budget bytes", "the byte budget")] {
        let f = fx_bare(Some(500_000)).await;
        env(&f, true);
        let d = tempfile::tempdir().unwrap();
        let (ds, _) = with_fake(&f, reader(d.path(), 3, last, 4));
        let key = parquet_item(&ds).await;
        let done = wait_ds(&ds, &key, ItemState::Ready).await;
        assert_eq!((done.rows, done.note.clone()), (Some(3), Some(format!("prepared the first 3 rows (cut at {budget})"))), "not a failure of the whole item");
    }
}

#[tokio::test]
async fn the_daemon_keeps_its_own_cap_whatever_the_reader_writes() {
    let f = fx_bare(Some(500_000)).await;
    env(&f, true);
    let d = tempfile::tempdir().unwrap();
    // The reader ignores its budget of 2 rows, writes 5 and says nothing.
    let (ds, jobs) = with_fake_caps(&f, reader(d.path(), 5, "", 0), Mechanism::Bwrap, Caps { rows: 2, bytes: 1 << 30 });
    let key = parquet_item(&ds).await;
    let done = wait_ds(&ds, &key, ItemState::Ready).await;
    assert_eq!(jobs.lock().unwrap()[0].argv.iter().rev().nth(2).map(String::as_str), Some("2"));
    assert_eq!((done.rows, done.note.as_deref()), (Some(2), Some("prepared the first 2 rows (cut at the row budget)")));
}

/// The script's pure counting (`rows_out`), loaded from the embedded text by plain Python with `-I`; pyarrow is never imported.
#[test]
fn the_scripts_budgets_stop_it_cleanly_and_drop_a_large_cell() {
    let d = tempfile::tempdir().unwrap();
    let script = d.path().join("parquet_rows.py");
    std::fs::write(&script, super::parquet::SCRIPT).unwrap();
    let driver = "import importlib.util, io, json, sys\nspec = importlib.util.spec_from_file_location('pr', sys.argv[1])\nm = importlib.util.module_from_spec(spec)\nspec.loader.exec_module(m)\nnames = ['q', 'a', None, None]\nbatches = [{'q': ['one', 'two'], 'a': ['1', 'x' * 300]}, {'q': ['three'], 'a': ['3']}]\nout = []\nfor b in [(10, 10**9, 100), (1, 10**9, 1000), (10, 30, 1000), (3, 10**9, 1000)]:\n    w = io.StringIO()\n    r = m.rows_out(batches, names, *b, w)\n    out.append([list(r), w.getvalue()])\nprint(json.dumps(out))\nprint('pyarrow' in sys.modules)\n";
    let out = std::process::Command::new("python3").args(["-I", "-c", driver]).arg(&script).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8(out.stdout).unwrap();
    let mut lines = text.lines();
    let got: Value = serde_json::from_str(lines.next().unwrap()).unwrap();
    let one = "{\"i\":\"one\",\"s\":\"1\"}\n";
    // The cell above its budget drops that row, counted; nothing is cut.
    assert_eq!(got[0], json!([[2, 1, null], format!("{one}{{\"i\":\"three\",\"s\":\"3\"}}\n")]));
    // The row budget: one row, then it stops.
    assert_eq!(got[1], json!([[1, 0, "rows"], one]));
    // The byte budget: whole rows only.
    assert_eq!(got[2], json!([[1, 0, "bytes"], one]));
    // Exactly the rows there are: no budget reached.
    assert_eq!(got[3][0], json!([3, 0, null]));
    assert_eq!(lines.next(), Some("False"), "pyarrow is imported only by main");
}
