//! Export of a finding and of a report (security-checks.md section 20.4, rules E4, E5 and E7).

use serde_json::{json, Value};

use super::export::{file_name, Of, BYTES_MAX, FINDINGS_MAX};
use super::export_text::cell;
use super::test_rig::{rig, Rig, START};
use super::tests_code::token;
use super::tests_retest::{leaked, only};

const PLANTED: [&str; 5] = [";=1+1; \"=2\"\t=3\n =4;;\"\"@SUM(1);\"=5", "=HYPERLINK(\"http://evil.test\",\"x\")", "<script>alert(1)</script>", "![x](http://evil.test/i.png)", "a | b\n# head\r`z`"];

fn text_of(r: &Rig, of: &Of, format: &str) -> String {
    String::from_utf8(r.sec.export(of, format, "owner").unwrap().bytes).unwrap()
}

/// The rows of a CSV as a spreadsheet reads them.
fn rows(csv: &str) -> Vec<Vec<String>> {
    let (mut rows, mut row, mut cell, mut quoted) = (Vec::new(), Vec::new(), String::new(), false);
    let mut chars = csv.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => row.push(std::mem::take(&mut cell)),
            '\r' if !quoted && chars.peek() == Some(&'\n') => {
                chars.next();
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            c => cell.push(c),
        }
    }
    assert!(!quoted && row.is_empty() && cell.is_empty(), "the file ends with a row");
    rows
}

/// The cells as a program that takes `separator` for the comma reads them: a quote counts only at the start of a cell.
fn cells(csv: &str, separator: char) -> Vec<String> {
    let (mut cells, mut cell, mut quoted, mut start) = (Vec::new(), String::new(), false, true);
    let mut chars = csv.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if start => (quoted, start) = (true, false),
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            c if !quoted && (c == separator || c == '\r' || c == '\n') => {
                cells.push(std::mem::take(&mut cell));
                start = true;
            }
            c => {
                cell.push(c);
                start = false;
            }
        }
    }
    cells.push(cell);
    cells
}

fn no_cell_is_a_formula(csv: &str) {
    for separator in [',', ';', '\t'] {
        for c in cells(csv, separator) {
            let first = c.trim_start();
            assert!(!first.starts_with(['=', '+', '-', '@', '\u{ff1d}', '\u{ff0b}', '\u{ff0d}', '\u{ff20}']), "{separator:?}: {c:?}\n{csv}");
        }
    }
}

/// The Markdown without what is inert: indented code blocks (after a blank line and no list item) and code spans.
fn live(md: &str) -> String {
    let (mut out, mut in_block, mut before, mut blank) = (String::new(), false, String::new(), false);
    for line in md.split('\n') {
        assert!(!line.contains('\r'), "a lone CR ends a line in Markdown");
        let indented = line.starts_with("    ");
        in_block = indented && (in_block || (blank && !before.trim_start().starts_with("- ")));
        if !in_block {
            for (i, part) in line.split('`').enumerate() {
                if i % 2 == 0 {
                    out.push_str(part);
                }
            }
            out.push('\n');
        }
        blank = line.trim().is_empty();
        if !blank && !in_block {
            before = line.to_string();
        }
    }
    out
}

/// A finding with a planted text in every text field, the store written directly.
async fn planted_all(r: &Rig, text: &str) -> String {
    let (_, f) = leaked(r).await;
    r.sec.store.conn().execute("UPDATE findings SET title=?1, place=?1, caveat=?1, fix=?1, severity=?1, accepted_reason=?1, accepted_until=?2, state='accepted'", rusqlite::params![text, START + 86_400]).unwrap();
    r.sec.store.put_evidence(&f.id, "supporting", text).unwrap();
    r.sec.store.conn().execute("INSERT INTO retests(id,finding,at,tool_version,check_version,run,result,reason) VALUES('v_1',?1,?2,?3,1,?3,?3,?3)", rusqlite::params![f.id, START, text]).unwrap();
    r.sec.store.conn().execute("INSERT INTO finding_tickets(finding,ticket) VALUES(?1,?2)", rusqlite::params![f.id, text]).unwrap();
    r.sec.store.conn().execute("INSERT INTO reviews(finding,claim,raw,lines) VALUES(?1,?2,x'00',1)", rusqlite::params![f.id, text]).unwrap();
    f.id
}

#[tokio::test]
async fn a_planted_text_in_every_field_is_inert_in_every_format() {
    for text in PLANTED {
        let r = rig();
        let id = planted_all(&r, text).await;
        let mut section = r.sec.config();
        section.targets[0].label = text.replace(['\n', '\r', '\t'], " ");
        r.owner_sets(serde_json::to_value(&section).unwrap());
        r.settings.write().unwrap().patch(json!({"seccheck": {"targets": section.targets}})).unwrap();
        r.sec.seal_current();
        for of in [Of::Finding(id.clone()), Of::Target(only(&r).target)] {
            let md = text_of(&r, &of, "md");
            let live = live(&md);
            for bad in ["=HYPERLINK", "<script", "![", "](", "http://", "# head", "| b"] {
                assert!(!live.contains(bad), "{bad} of {text:?}\n{md}");
            }
            assert!(live.lines().filter(|l| l.starts_with('#')).all(|l| ["# KAgent", "## Last run", "## Findings", "## Assets", "## Not checked", "### Finding"].iter().any(|h| l.starts_with(h))), "{md}");
            let csv = text_of(&r, &of, "csv");
            let rows = rows(&csv);
            assert_eq!((rows.len(), rows[0].len(), rows[1].len()), (2, 18, 18), "{csv}");
            assert!(rows[1].iter().all(|c| !c.starts_with(['=', '+', '-', '@', '\t', '\r', '\n'])), "{csv}");
            assert!(rows[1].iter().any(|c| c.replace('\'', "") == text), "the word is kept whole: {csv}");
            no_cell_is_a_formula(&csv);
            let json: Value = serde_json::from_str(&text_of(&r, &of, "json")).unwrap();
            let f = &json["findings"][0];
            assert_eq!((f["where"].as_str(), f["fix"].as_str(), f["retests"][0]["reason"].as_str()), (Some(text), Some(text), Some(text)));
        }
    }
}

#[test]
fn a_cell_that_could_be_a_formula_starts_with_a_quote_mark() {
    for start in ["=", "+", "-", "@", "\t", "\r", "\n"] {
        assert_eq!(cell(&format!("{start}1")), format!("\"'{start}1\""), "{start:?}");
    }
    assert_eq!(cell("a \"b\"\nc,d"), "\"a \"\"b\"\"\nc,d\"");
    for start in [" =", "  +", "\u{a0}@", "\u{ff1d}", "\u{ff0b}", "\u{ff0d}", " \u{ff20}"] {
        assert_eq!(cell(&format!("{start}1")), format!("\"'{start}1\""), "{start:?}");
    }
    // Where another program could start a cell of its own.
    for (text, safe) in [("a;=1", "a;'=1"), ("a; +1", "a;' +1"), ("a\t-1", "a\t'-1"), ("a\n@1", "a\n'@1"), ("a;\"=1", "a;'\"\"=1"), ("a;b - c", "a;b - c")] {
        assert_eq!(cell(text), format!("\"{safe}\""), "{text:?}");
    }
}

#[tokio::test]
async fn an_export_holds_what_the_report_shows_and_nothing_read_anew() {
    let r = rig();
    let (dir, f) = leaked(&r).await;
    // The target changes and goes: the export is of what is stored.
    std::fs::remove_dir_all(&dir).unwrap();
    let target = f.target.clone();
    let json: Value = serde_json::from_str(&text_of(&r, &Of::Target(target.clone()), "json")).unwrap();
    assert_eq!((json["formatVersion"].as_u64(), json["toolVersion"].as_str(), json["madeAt"].as_i64()), (Some(1), Some(env!("CARGO_PKG_VERSION")), Some(r.sec.now())));
    assert_eq!((json["target"]["id"].as_str(), json["run"]["checks"][0]["check"].as_str()), (Some(target.as_str()), Some("secrets")));
    assert_eq!(json["findings"][0]["evidence"][0]["text"], "config.py:1\nGITHUB = [secret: GitHub token]");
    assert_eq!(json["notice"], "No findings is not proof of safety.");
    assert!(json["notChecked"].as_array().unwrap().iter().any(|l| l.as_str().unwrap().contains("has not run")));
    for format in ["md", "json", "csv"] {
        for of in [Of::Target(target.clone()), Of::Finding(f.id.clone())] {
            let text = text_of(&r, &of, format);
            assert!(!text.contains(&token()), "{format}");
            assert!(text.contains("No findings is not proof of safety.") && text.contains(&f.id), "{format}\n{text}");
        }
    }
}

#[tokio::test]
async fn evidence_that_was_changed_fails_the_export_and_a_cap_refuses_it() {
    let r = rig();
    let (_, f) = leaked(&r).await;
    let sha = &f.evidence[0].sha256;
    let file = r.dir.path().join("data/seccheck/evidence").join(&sha[..2]).join(sha);
    std::fs::write(&file, "changed").unwrap();
    for format in ["md", "json"] {
        assert_eq!(r.sec.export(&Of::Finding(f.id.clone()), format, "owner").err().unwrap().code, "evidence_mismatch", "{format}");
    }
    std::fs::remove_file(&file).unwrap();
    assert_eq!(r.sec.export(&Of::Target(f.target.clone()), "md", "owner").err().unwrap().code, "evidence_mismatch");
    // CSV holds no evidence.
    assert!(r.sec.export(&Of::Finding(f.id.clone()), "csv", "owner").is_ok());
    r.sec.store.conn().execute("DELETE FROM evidence", []).unwrap();
    for i in 0..(BYTES_MAX / (60 * 1024) + 2) {
        r.sec.store.put_evidence(&f.id, "supporting", &format!("{i} {}", "a ".repeat(30 * 1024))).unwrap();
    }
    assert_eq!(r.sec.export(&Of::Finding(f.id.clone()), "json", "owner").err().unwrap().code, "too_large");
    r.sec.store.conn().execute("DELETE FROM evidence", []).unwrap();
    let insert = "INSERT INTO findings(id,target,check_id,severity,title,place,caveat,fix,state,first_seen,last_seen) VALUES(?1,?2,'files','low','t','p','c','f','open',0,0)";
    for i in 1..FINDINGS_MAX {
        r.sec.store.conn().execute(insert, rusqlite::params![format!("f_{i}"), f.target]).unwrap();
    }
    assert!(r.sec.export(&Of::Target(f.target.clone()), "csv", "owner").is_ok(), "{FINDINGS_MAX} findings are within the cap");
    r.sec.store.conn().execute(insert, rusqlite::params!["f_over", f.target]).unwrap();
    let over = r.sec.export(&Of::Target(f.target.clone()), "csv", "owner").err().unwrap();
    assert_eq!((over.code, over.status().as_u16()), ("too_large", 409));
}

#[tokio::test]
async fn the_route_sends_a_file_with_fixed_headers_and_one_audit_line_without_a_word_of_the_finding() {
    let r = rig();
    let (_, f) = leaked(&r).await;
    // Neither the switch nor cloudReports has a say.
    r.owner_sets(json!({"enabled": false, "cloudReports": false}));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    let app = super::http::routes::<()>(r.sec.clone());
    let served = tokio::spawn(async move { axum::serve(listener, app).await });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let get = |path: String| client.get(format!("http://{at}/seccheck/{path}")).send();
    for (format, kind) in [("md", "text/markdown; charset=utf-8"), ("json", "application/json"), ("csv", "text/csv; charset=utf-8")] {
        let answer = get(format!("targets/{}/export?format={format}", f.target)).await.unwrap();
        let header = |name: &str| answer.headers()[name].to_str().unwrap().to_string();
        assert_eq!(answer.status(), 200);
        assert_eq!(header("content-type"), kind);
        assert_eq!(header("content-disposition"), format!("attachment; filename=\"kagent-security-{}-2027-01-15.{format}\"", f.target));
        assert_eq!((header("x-content-type-options").as_str(), header("cache-control").as_str()), ("nosniff", "no-store"));
    }
    assert_eq!(get(format!("findings/{}/export?format=exe", f.id)).await.unwrap().status(), 400);
    assert_eq!(get("findings/f_none/export?format=md".into()).await.unwrap().status(), 404);
    assert_eq!(get("targets/t_none/export?format=md".into()).await.unwrap().status(), 404);
    let lines: Vec<Value> = r.records.kept.lock().unwrap().iter().filter(|a| a["phase"] == "export").cloned().collect();
    assert_eq!(lines.len(), 3);
    assert_eq!((lines[0]["target"].as_str(), lines[0]["format"].as_str(), lines[0]["findings"].as_u64()), (Some(f.target.as_str()), Some("md"), Some(1)));
    assert!(!json!(lines).to_string().contains("config.py"));
    r.records.broken.store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(get(format!("findings/{}/export?format=md", f.id)).await.unwrap().status(), 500);
    served.abort();
}

#[test]
fn the_file_name_takes_no_word_of_the_target_but_its_id() {
    assert_eq!(file_name("t_8f/../\"\r\n", START, "md"), "kagent-security-t_8f-2027-01-15.md");
}

#[tokio::test]
async fn the_archive_holds_the_three_files_the_evidence_and_the_manifest() {
    let r = rig();
    let (_, f) = leaked(&r).await;
    let made = r.sec.export(&Of::Target(f.target.clone()), "zip", "owner").unwrap();
    assert_eq!((made.content_type, made.name.ends_with(".zip")), ("application/zip", true));
    assert_eq!(crate::seccheck::zip::check(&made.bytes), Ok(()));
    let holds = |name: &str| made.bytes.windows(name.len()).any(|w| w == name.as_bytes());
    for name in ["report.md", "findings.json", "findings.csv", "manifest.json", f.evidence[0].sha256.as_str()] {
        assert!(holds(name), "{name}");
    }
    assert!(!holds(&token()));
    let sha = &f.evidence[0].sha256;
    std::fs::write(r.dir.path().join("data/seccheck/evidence").join(&sha[..2]).join(sha), "changed").unwrap();
    assert_eq!(r.sec.export(&Of::Target(f.target), "zip", "owner").err().unwrap().code, "evidence_mismatch");
}

#[tokio::test]
async fn retests_and_evidence_are_in_the_text_formats() {
    let r = rig();
    let (_, f) = leaked(&r).await;
    super::tests_retest::retest(&r.sec, &f.id).await;
    for of in [Of::Finding(f.id.clone()), Of::Target(f.target.clone())] {
        let md = text_of(&r, &of, "md");
        assert!(md.contains("- Retests: 1\n  - ") && md.contains("`still_there` - `the check found it again`"), "{md}");
        assert!(md.contains("\nEvidence, `proof`:\n\n    config.py:1\n    GITHUB = [secret: GitHub token]"), "{md}");
        assert!(!live(&md).contains("GITHUB"), "the evidence is inert text");
        let rows = rows(&text_of(&r, &of, "csv"));
        assert_eq!((rows[0][14].as_str(), rows[1][14].as_str()), ("retests", "1"));
        assert!(rows[1][15].starts_with("still_there "), "{rows:?}");
    }
}

#[tokio::test]
async fn an_export_holds_nothing_of_another_target_and_no_more_than_the_report() {
    let r = rig();
    let (_, f) = leaked(&r).await;
    let other = super::tests_code_runs::planted(&r, "elsewhere", &[("other-name.py", &format!("GITHUB = \"{}\"\n", token()))]);
    super::tests_runs::run(&r, &other.id, "secrets").await.unwrap();
    // A proof that is redirected: the host it named is an address seen, not a target.
    let (site, _) = r.site("shop.example");
    *r.net.answer.lock().unwrap() = Some(Ok(super::proof::Answer { status: 302, location: Some("https://redirect-host.example.net/x".into()), ..Default::default() }));
    assert_eq!(r.sec.verify(&site.id, "owner").await.unwrap_err().code, "not_proven");
    let on_page = r.sec.store.assets(Some(&site.id)).unwrap();
    assert!(on_page.iter().any(|a| !a.in_scope && a.value == "redirect-host.example.net"), "{on_page:?}");
    for format in ["md", "json", "csv"] {
        let mine = text_of(&r, &Of::Target(f.target.clone()), format);
        assert!(!mine.contains("other-name.py") && !mine.contains(&other.id), "{mine}");
        let theirs = text_of(&r, &Of::Target(site.id.clone()), format);
        assert!(!theirs.contains("redirect-host"), "{format}: {theirs}");
    }
    let json: Value = serde_json::from_str(&text_of(&r, &Of::Target(site.id), "json")).unwrap();
    assert_eq!((json["run"]["checks"][0]["why"].as_str(), json["otherAssets"].as_u64()), (Some("the proof was not found; why is on the page"), Some(on_page.iter().filter(|a| !a.in_scope).count() as u64)));
}

/// Pieces of evidence of one kind of byte, about `total` bytes in all.
fn fill(r: &Rig, finding: &str, byte: char, total: usize) {
    r.sec.store.conn().execute("DELETE FROM evidence", []).unwrap();
    let piece = 60 * 1024;
    for i in 0..total / piece {
        r.sec.store.put_evidence(finding, "supporting", &format!("{i:05}{}", byte.to_string().repeat(piece - 5))).unwrap();
    }
}

fn refused(r: &Rig, finding: &str, format: &str) -> String {
    let refusal = r.sec.export(&Of::Finding(finding.to_string()), format, "owner").err().unwrap();
    assert_eq!(refusal.code, "too_large", "{refusal:?}");
    refusal.message
}

#[tokio::test]
async fn a_cap_is_checked_part_by_part_before_the_archive_and_again_after() {
    let r = rig();
    let (_, f) = leaked(&r).await;
    // Under the cap as evidence, six times as long as JSON writes it.
    fill(&r, &f.id, '\u{2}', BYTES_MAX - 1024 * 1024);
    assert!(refused(&r, &f.id, "zip").starts_with("the files of the export would be larger than 20 MiB"));
    // A single file has no parts: the check of the finished bytes refuses it.
    assert!(refused(&r, &f.id, "json").starts_with("the export would be larger than 20 MiB"));
}

#[tokio::test]
async fn one_export_at_a_time() {
    let r = rig();
    let (_, f) = leaked(&r).await;
    let of = Of::Finding(f.id.clone());
    let one = r.sec.exporting.lock().unwrap();
    let second = r.sec.export(&of, "csv", "owner").err().unwrap();
    assert_eq!((second.code, second.status().as_u16()), ("busy", 409));
    assert_eq!(second.message, "another export is being made: try again when it has finished");
    drop(one);
    assert!(r.sec.export(&of, "csv", "owner").is_ok());
}
