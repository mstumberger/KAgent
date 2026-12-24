//! The rows of a dataset on disk (training.md section 18.4): read with bounds, the fields found under their usual names, the bounds of a
//! teacher's sample, a secret in any field dropped (the import is `dataset_import.rs`). A row is data: its text is never read as an
//! instruction to KAgent.

use std::io::{BufRead, BufReader, Read};
use std::path::Path;

use serde_json::Value;

pub const MAX_LINES: usize = 200_000;
pub const MAX_LINE: usize = 256 * 1024;
/// A `.json` file is read whole: above this it is refused (`.jsonl` is read a line at a time).
pub const MAX_JSON_FILE: u64 = 16 * 1024 * 1024;
/// The most data files one dataset holds.
pub const MAX_FILES: usize = 64;
const INSTRUCTION: [&str; 4] = ["instruction", "prompt", "question", "problem"];
const SOLUTION: [&str; 6] = ["solution", "output", "response", "completion", "answer", "code"];

/// A usable row.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub instruction: String,
    pub solution: String,
    pub explanation: String,
    pub tests: String,
}

/// Why a row is not used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowDrop {
    Schema,
    Secret,
}

fn first(v: &Value, names: &[&str]) -> String {
    names.iter().find_map(|n| v.get(*n).and_then(Value::as_str).filter(|s| !s.trim().is_empty())).unwrap_or("").trim().to_string()
}

/// Code given in a fence becomes the code of the fence; code that still holds one, or a fence without a function, is no code.
fn plain_code(text: String) -> Option<String> {
    if !text.contains("```") {
        return Some(text);
    }
    super::eval::extract_code(&text).map(|c| c.trim().to_string()).filter(|c| !c.contains("```"))
}

/// A row of a dataset as a sample's fields, checked against the bounds of a teacher's sample.
pub fn row_of(v: &Value) -> Result<Row, RowDrop> {
    if !v.is_object() {
        return Err(RowDrop::Schema);
    }
    let instruction = first(v, &INSTRUCTION);
    let solution = plain_code(first(v, &SOLUTION)).ok_or(RowDrop::Schema)?;
    let tests = plain_code(first(v, &["tests", "test"])).ok_or(RowDrop::Schema)?;
    let explanation = first(v, &["explanation", "rationale"]);
    let n = |s: &str| s.chars().count();
    if !(20..=8_000).contains(&n(&instruction)) || !(10..=24_000).contains(&n(&solution)) || n(&explanation) > 6_000 || n(&tests) > 24_000 {
        return Err(RowDrop::Schema);
    }
    let row = Row { instruction, solution, explanation, tests };
    if [&row.instruction, &row.solution, &row.explanation, &row.tests].iter().any(|f| kagent_core::secrets::find_secret(f).is_some()) {
        return Err(RowDrop::Secret);
    }
    Ok(row)
}

/// One line into `buf`: `(done, fits)`. `done` at the end of the file; a line longer than `MAX_LINE` is read to its end and does not fit.
fn bounded_line(reader: &mut impl BufRead, buf: &mut Vec<u8>) -> std::io::Result<(bool, bool)> {
    buf.clear();
    let n = reader.by_ref().take(MAX_LINE as u64 + 1).read_until(b'\n', buf)?;
    if n == 0 {
        return Ok((true, false));
    }
    if buf.len() > MAX_LINE && buf.last() != Some(&b'\n') {
        let mut rest = Vec::new();
        loop {
            rest.clear();
            let m = reader.by_ref().take(MAX_LINE as u64).read_until(b'\n', &mut rest)?;
            if m == 0 || rest.last() == Some(&b'\n') {
                break;
            }
        }
        return Ok((false, false));
    }
    Ok((false, true))
}

/// Every row of a `.jsonl` or `.json` file in order, to `f`; `f` answers false to stop.
pub fn each_row(path: &Path, f: impl FnMut(Result<Row, RowDrop>) -> bool) -> std::io::Result<()> {
    let json = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"));
    each_row_in(&mut std::fs::File::open(path)?, json, f)
}

/// Every row read from `input` (a `.json` array when `json`, else one object per line), to `f`; `f` answers false to stop. What is not
/// read of `input` stays in it (the import hashes the rest).
pub fn each_row_in(input: &mut impl Read, json: bool, mut f: impl FnMut(Result<Row, RowDrop>) -> bool) -> std::io::Result<()> {
    each_object_in(input, json, |v| f(v.ok_or(RowDrop::Schema).and_then(|v| row_of(&v))))
}

/// The bounded reading under `each_row_in`: every value read from `input`, or `None` for one that cannot be read (a line above `MAX_LINE`,
/// text that is not JSON, a `.json` file that is not an array), to `f`; `f` answers false to stop. At most `MAX_LINES` lines or values.
/// The rows of a dataset from the Hub are read through it too (datasets.md section 7).
pub fn each_object_in(input: &mut impl Read, json: bool, mut f: impl FnMut(Option<Value>) -> bool) -> std::io::Result<()> {
    if json {
        let mut text = String::new();
        input.take(MAX_JSON_FILE + 1).read_to_string(&mut text)?;
        let rows = match serde_json::from_str::<Value>(&text) {
            Ok(Value::Array(items)) => items,
            _ => {
                f(None);
                return Ok(());
            }
        };
        for v in rows.into_iter().take(MAX_LINES) {
            if !f(Some(v)) {
                break;
            }
        }
        return Ok(());
    }
    let mut reader = BufReader::new(input);
    let mut buf = Vec::new();
    for _ in 0..MAX_LINES {
        let (done, fits) = bounded_line(&mut reader, &mut buf)?;
        if done {
            break;
        }
        if fits && String::from_utf8_lossy(&buf).trim().is_empty() {
            continue;
        }
        let v = if fits { serde_json::from_slice::<Value>(&buf).ok() } else { None };
        if !f(v) {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_row_is_read_from_its_usual_fields_and_a_fence_gives_its_code() {
        let r = row_of(&json!({"prompt": "Write fn twice(x: u32) -> u32 that doubles x.", "response": "```rust\npub fn twice(x: u32) -> u32 { x * 2 }\n```", "rationale": "Doubling."})).unwrap();
        assert_eq!(r.solution, "pub fn twice(x: u32) -> u32 { x * 2 }");
        assert_eq!(r.explanation, "Doubling.");
        assert!(r.tests.is_empty());
        let r = row_of(&json!({"instruction": "", "question": "Write fn one() -> u8 returning the number one.", "code": "pub fn one() -> u8 { 1 }", "test": "#[test] fn t() { assert_eq!(super::one(), 1); }"})).unwrap();
        assert!(r.instruction.starts_with("Write fn one") && r.tests.starts_with("#[test]"));
    }

    #[test]
    fn a_row_outside_the_bounds_or_with_a_secret_is_dropped() {
        assert_eq!(row_of(&json!({"instruction": "short", "solution": "pub fn a() {}"})), Err(RowDrop::Schema));
        assert_eq!(row_of(&json!({"instruction": "Write a function that does a thing well.", "solution": "x"})), Err(RowDrop::Schema));
        assert_eq!(row_of(&json!({"instruction": "Write a function that does a thing well."})), Err(RowDrop::Schema));
        assert_eq!(row_of(&json!(["not", "an", "object"])), Err(RowDrop::Schema));
        assert_eq!(row_of(&json!({"instruction": "x".repeat(8_001), "solution": "pub fn a() {}"})), Err(RowDrop::Schema));
        let key = format!("ghp_{}", "m4n5b6v7".repeat(3));
        assert_eq!(row_of(&json!({"instruction": "Write a function that returns the token.", "solution": format!("pub fn k() -> &'static str {{ \"{key}\" }}")})), Err(RowDrop::Secret));
    }

    #[test]
    fn lines_are_bounded_counted_and_a_json_file_is_an_array() {
        let d = tempfile::tempdir().unwrap();
        let good = json!({"instruction": "Write fn zero() -> u8 that returns zero.", "solution": "pub fn zero() -> u8 { 0 }"}).to_string();
        let long = format!("{{\"instruction\": \"{}\"}}", "y".repeat(MAX_LINE + 10));
        std::fs::write(d.path().join("a.jsonl"), format!("{good}\n\nnot json\n{long}\n{good}\n")).unwrap();
        let mut got = Vec::new();
        each_row(&d.path().join("a.jsonl"), |r| {
            got.push(r.is_ok());
            true
        })
        .unwrap();
        assert_eq!(got, vec![true, false, false, true], "the empty line is skipped, the broken and the long one are schema drops");
        std::fs::write(d.path().join("b.json"), format!("[{good}, {{\"x\": 1}}]")).unwrap();
        let mut n = 0;
        each_row(&d.path().join("b.json"), |r| {
            n += usize::from(r.is_ok());
            true
        })
        .unwrap();
        assert_eq!(n, 1);
        std::fs::write(d.path().join("c.json"), good).unwrap();
        let mut seen = Vec::new();
        each_row(&d.path().join("c.json"), |r| {
            seen.push(r.is_ok());
            true
        })
        .unwrap();
        assert_eq!(seen, vec![false], "a .json file is an array of objects");
    }
}
