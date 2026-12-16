//! Claude Code's commands as skills (import.md section 9). Fixtures are written from documentation, not recorded: invented commands
//! in a temporary home, with canaries that must never be run, read or shown.

use std::path::{Path, PathBuf};

use super::commands::{import, scan, skill_text, Command};
use super::*;

const CANARY: &str = "CANARY-5f3a-never-read";

fn home() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn user(home: &Path, rel: &str, text: &str) {
    put(&home.join(".claude/commands").join(rel), text);
}

fn one(home: &Path) -> Command {
    let s = scan(home);
    assert_eq!(s.commands.len(), 1, "{:?}", s.files);
    s.commands.into_iter().next().unwrap()
}

#[test]
fn a_command_becomes_a_skill_with_its_description_and_without_the_tool_permissions() {
    let h = home();
    user(h.path(), "review.md", "---\ndescription: Review the diff\nallowed-tools: Bash(git diff:*), Bash(rm:*)\nmodel: opus\nargument-hint: [file]\n---\nLook at the diff of $ARGUMENTS and say what is wrong.\n");
    let c = one(h.path());
    assert_eq!((c.name.as_str(), c.description.as_str(), c.key.as_str()), ("review", "Review the diff", "user:review.md"));
    let ignored: Vec<&str> = c.ignored.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(ignored, ["allowed-tools", "model", "argument-hint"]);
    assert!(c.ignored[0].1.contains("rm:*"), "the value is listed as text on the card");
    let text = skill_text(&c);
    assert!(text.contains("description: Review the diff") && text.contains("name: review"), "{text}");
    assert!(!text.contains("allowed-tools") && !text.contains("Bash(rm") && !text.contains("opus"), "no permission reaches the skill: {text}");
    assert!(text.contains("the request that follows /review in the message") && !text.contains("$ARGUMENTS"), "{text}");
    assert_eq!(c.args, "mapped");
    let doc = kagent_core::skills::frontmatter::parse(&text).unwrap();
    assert_eq!((doc.name.as_str(), doc.description.as_str()), ("review", "Review the diff"));
}

#[test]
fn without_a_description_the_first_line_of_the_body_is_one_and_a_folder_is_a_prefix() {
    let h = home();
    user(h.path(), "git/commit.md", "# Commit the work\n\nRun the tests first.\n");
    let c = one(h.path());
    assert_eq!((c.name.as_str(), c.description.as_str()), ("git-commit", "Commit the work"));
}

#[test]
fn bang_lines_and_file_references_are_text_that_is_never_run_or_read() {
    let h = home();
    let marker = h.path().join("ran-marker");
    let secret = h.path().join("secret.txt");
    std::fs::write(&secret, CANARY).unwrap();
    user(h.path(), "ctx.md", &format!("Status: !`touch {m}`\n!touch {m}\nSee @{s} and @src/main.rs, mail a@b.example.\n", m = marker.display(), s = secret.display()));
    let c = one(h.path());
    assert_eq!(c.runs.len(), 2, "{:?}", c.runs);
    assert_eq!(c.refs.len(), 2, "an address with an @ inside is not a reference: {:?}", c.refs);
    assert!(c.refs.iter().any(|r| r == "@src/main.rs"));
    let text = skill_text(&c);
    assert!(text.contains("NOT run") && text.contains("NOT read"), "the skill says it: {text}");
    assert!(text.contains("touch"), "the text stays text");
    assert!(!text.contains(CANARY), "a referenced file is not read");
    assert!(!marker.exists(), "nothing was run");
}

#[test]
fn positional_arguments_are_named_as_not_supported() {
    let h = home();
    user(h.path(), "p.md", "Compare $1 with $2.\n");
    let c = one(h.path());
    assert_eq!(c.args, "positional");
    assert!(skill_text(&c).contains("$1"));
}

#[test]
fn a_link_a_huge_file_a_bad_name_and_a_deep_folder_are_skipped_with_a_line() {
    let h = home();
    let outside = h.path().join("outside.md");
    std::fs::write(&outside, "secret outside").unwrap();
    user(h.path(), "ok.md", "fine\n");
    let dir = h.path().join(".claude/commands");
    std::os::unix::fs::symlink(&outside, dir.join("link.md")).unwrap();
    std::os::unix::fs::symlink(h.path(), dir.join("linkdir")).unwrap();
    put(&dir.join("huge.md"), &"x".repeat(101 * 1024));
    put(&dir.join("a/b/c/d/deep.md"), "deep\n");
    put(&dir.join("....md"), "no name\n");
    let s = scan(h.path());
    let names: Vec<&str> = s.commands.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["ok"], "{:?}", s.files);
    let lines: String = s.files.iter().filter_map(|f| f.error.clone()).collect::<Vec<_>>().join("|");
    for want in ["is a link", "over 100 KB", "too deep"] {
        assert!(lines.contains(want), "{want} in {lines}");
    }
    assert!(!format!("{:?}", s.commands).contains("secret outside"));
}

#[test]
fn the_commands_of_a_project_folder_named_in_claude_json_are_found() {
    let h = home();
    let proj = h.path().join("work/app");
    put(&proj.join(".claude/commands/deploy.md"), "Deploy it.\n");
    put(&h.path().join(".claude.json"), &format!("{{\"projects\": {{\"{}\": {{}}, \"relative/x\": {{}}}}}}", proj.display()));
    let c = one(h.path());
    assert_eq!(c.key, format!("project:{}:deploy.md", proj.display()));
}

fn installed(names: &[&str]) -> Vec<Installed> {
    names.iter().map(|n| Installed { name: n.to_string(), source: SkillSource::User, real_dir: PathBuf::from(format!("/nowhere/{n}")) }).collect()
}

#[tokio::test]
async fn an_import_writes_one_skill_that_the_library_reads_and_never_over_a_name() {
    let h = home();
    user(h.path(), "review.md", "---\ndescription: Review\n---\nbody $ARGUMENTS\n");
    user(h.path(), "mine.md", "taken\n");
    let root = h.path().join("config/skills-imported");
    let cmds = scan(h.path()).commands;
    let (out, _) = import(&cmds, &installed(&["mine"]), &root).await;
    assert_eq!(out.imported, ["review"]);
    assert_eq!(out.skipped, [Skipped { name: "mine".into(), reason: NAME_EXISTS.into() }]);
    let file = std::fs::read_to_string(root.join("review/SKILL.md")).unwrap();
    assert!(file.contains("body the request that follows /review"), "{file}");
    assert!(!root.join("mine").exists());
    let (again, _) = import(&cmds, &installed(&["mine"]), &root).await;
    assert!(again.imported.is_empty() && again.skipped.iter().any(|s| s.name == "review" && s.reason == NAME_EXISTS), "the same file twice is name exists");
    assert!(!super::copy::staging_dir(&root).exists(), "no staging folder is left");
    let read = read_skill(&root.join("review"), SkillSource::Imported).unwrap();
    assert_eq!(read.description, "Review");
}

#[test]
fn what_is_beyond_the_limits_is_named_and_a_folder_is_read_only_so_far() {
    let h = home();
    let dir = h.path().join(".claude/commands");
    for i in 0..205 {
        put(&dir.join(format!("c{i:03}.md")), "x\n");
    }
    let s = scan(h.path());
    assert_eq!(s.commands.len(), 200);
    let notes: String = s.files.iter().filter_map(|f| f.error.clone()).collect::<Vec<_>>().join("|");
    assert!(notes.contains("5 commands not read"), "{notes}");
    let h = home();
    let many: Vec<String> = (0..53).map(|i| format!("\"/nonexistent/p{i:02}\": {{}}")).collect();
    put(&h.path().join(".claude.json"), &format!("{{\"projects\": {{{}}}}}", many.join(",")));
    let notes: String = scan(h.path()).files.iter().filter_map(|f| f.error.clone()).collect::<Vec<_>>().join("|");
    assert!(notes.contains("3 project folders not read"), "{notes}");
}

#[test]
fn a_secret_in_a_command_never_reaches_the_skill_or_the_card() {
    let h = home();
    let secret = "sk-ant-FAKEFAKEFAKEFAKEFAKEFAKE1234";
    user(h.path(), "k.md", &format!("---\ndescription: use {secret}\nmodel: {secret}\n---\nrun with API_KEY={secret}\n!`echo {secret}`\nsee @{secret}\n"));
    let c = one(h.path());
    let all = format!("{} {:?} {:?} {:?} {}", skill_text(&c), c.runs, c.refs, c.ignored, c.description);
    assert!(!all.contains(secret), "{all}");
}

#[test]
fn two_commands_with_one_skill_name_write_one_and_record_one() {
    let h = home();
    user(h.path(), "deploy.md", "from the user\n");
    let proj = h.path().join("work/app");
    put(&proj.join(".claude/commands/deploy.md"), "from the project\n");
    put(&h.path().join(".claude.json"), &format!("{{\"projects\": {{\"{}\": {{}}}}}}", proj.display()));
    let cmds = scan(h.path()).commands;
    assert_eq!(cmds.len(), 2);
    let root = h.path().join("config/skills-imported");
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let (out, written) = rt.block_on(import(&cmds, &[], &root));
    assert_eq!((out.imported.len(), out.skipped.len(), written.len()), (1, 1, 1), "{out:?}");
    assert_eq!(out.skipped[0].reason, NAME_EXISTS);
    let records = super::commands::records(&cmds, &written);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].path, cmds.iter().find(|c| c.key == written[0]).unwrap().path);
}
