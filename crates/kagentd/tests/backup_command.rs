//! `kagentd backup` as a program (docs/specs/backup.md): its exit codes, and what a TERM and a kill leave behind. Under a temporary `KAGENT_HOME`.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

fn program(home: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_kagentd"));
    c.arg("backup").args(args).env("KAGENT_HOME", home).env("HOME", home).env_remove("KAGENT_KEYRING").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    c
}

fn run(home: &Path, args: &[&str]) -> (i32, String) {
    let Output { status, stdout, stderr } = program(home, args).output().unwrap();
    (status.code().unwrap_or(-1), String::from_utf8_lossy(&stdout).into_owned() + &String::from_utf8_lossy(&stderr))
}

fn names(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n != ".lock").collect()
}

fn home() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("config")).unwrap();
    std::fs::create_dir_all(d.path().join("data/sessions")).unwrap();
    std::fs::write(d.path().join("config/settings.json"), "{}").unwrap();
    d
}

#[test]
fn make_list_verify_and_the_exit_codes() {
    let d = home();
    let (code, said) = run(d.path(), &["--dry-run"]);
    assert!(code == 0 && said.contains("dry run") && !d.path().join("backups").exists(), "{said}");
    let (code, said) = run(d.path(), &[]);
    assert_eq!(code, 0, "{said}");
    let file = d.path().join("backups").join(&names(&d.path().join("backups"))[0]);
    assert!(said.contains(file.to_str().unwrap()), "{said}");
    let (code, said) = run(d.path(), &["list"]);
    assert!(code == 0 && said.contains(file.to_str().unwrap()), "{said}");
    assert_eq!(run(d.path(), &["verify", file.to_str().unwrap()]).0, 0);
    std::fs::OpenOptions::new().write(true).open(&file).unwrap().set_len(100).unwrap();
    let (code, said) = run(d.path(), &["verify", file.to_str().unwrap()]);
    assert!(code == 1 && said.contains("not good"), "{said}");
    for wrong in [vec!["list", "--with-keys"], vec!["nonsense"], vec!["--to"]] {
        assert_eq!(run(d.path(), &wrong).0, 2, "{wrong:?}");
    }
    std::fs::write(d.path().join("config/providers.json"), "{ not json").unwrap();
    let (code, said) = run(d.path(), &[]);
    assert!(code == 3 && said.contains("config/providers.json"), "{said}");
    assert_eq!(run(d.path(), &["--to", d.path().join("data").to_str().unwrap()]).0, 1);
}

/// The day files of the time tracker (section 3.3), through the program: in the backup, back under `worklog/`, and exit 3 without their folder.
#[test]
fn the_time_files_go_in_come_back_and_a_missing_folder_is_exit_3() {
    let d = home();
    std::fs::write(d.path().join("config/settings.json"), r#"{"tracker":{"worklog":{"folder":"~/hours"}}}"#).unwrap();
    std::fs::create_dir_all(d.path().join("hours/November")).unwrap();
    std::fs::write(d.path().join("hours/November/2026-11-03.json"), r#"{"date":"2026-11-03","rows":[]}"#).unwrap();
    std::fs::write(d.path().join("hours/November/notes.txt"), "not a day file").unwrap();
    let folder = d.path().join("hours");
    let (code, said) = run(d.path(), &["--dry-run"]);
    assert!(code == 0 && said.contains("1 day file of") && said.contains(folder.to_str().unwrap()), "{said}");
    let (code, said) = run(d.path(), &[]);
    assert!(code == 0 && said.contains("1 day file of") && said.contains(folder.to_str().unwrap()), "{said}");
    let file = d.path().join("backups").join(&names(&d.path().join("backups"))[0]);
    let into = d.path().join("back");
    let (code, said) = run(d.path(), &["restore", file.to_str().unwrap(), "--into", into.to_str().unwrap()]);
    assert!(code == 0 && said.contains("1 day file in") && said.contains("cp -rn"), "{said}");
    assert!(into.join("worklog/November/2026-11-03.json").is_file() && !into.join("worklog/November/notes.txt").exists());
    std::fs::remove_dir_all(&folder).unwrap();
    let (code, said) = run(d.path(), &[]);
    assert!(code == 3 && said.contains("the folder of the time files") && said.contains(folder.to_str().unwrap()), "{said}");
}

/// A file large enough that the run is still writing when the signal comes.
fn busy(d: &Path) -> std::process::Child {
    let mut f = std::io::BufWriter::new(std::fs::File::create(d.join("data/sessions/big.bin")).unwrap());
    let mut x = 88172645463325252u64;
    for _ in 0..(48 << 20) / 8 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        f.write_all(&x.to_le_bytes()).unwrap();
    }
    f.flush().unwrap();
    let child = program(d, &[]).spawn().unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    while !names(&d.join("backups")).iter().any(|n| n.ends_with(".partial")) {
        assert!(Instant::now() < end, "it never began to write");
        std::thread::sleep(Duration::from_millis(5));
    }
    child
}

#[test]
fn a_term_cleans_up_and_a_kill_is_cleaned_up_by_the_next_run() {
    let d = home();
    let child = busy(d.path());
    assert!(Command::new("kill").args(["-TERM", &child.id().to_string()]).status().unwrap().success());
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(names(&d.path().join("backups")).is_empty(), "{:?}", names(&d.path().join("backups")));

    let mut child = busy(d.path());
    child.kill().unwrap();
    child.wait().unwrap();
    let left = names(&d.path().join("backups"));
    assert!(!left.is_empty() && !left.iter().any(|n| n.ends_with(".tar.gz")), "no file with a backup's name: {left:?}");
    std::fs::remove_file(d.path().join("data/sessions/big.bin")).unwrap();
    assert_eq!(run(d.path(), &[]).0, 0);
    let left = names(&d.path().join("backups"));
    assert!(left.len() == 1 && left[0].ends_with(".tar.gz"), "{left:?}");
}
