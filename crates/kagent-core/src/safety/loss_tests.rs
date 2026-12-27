//! What a card says is destroyed, and that a danger word counts where a program runs (tools.md section 16).

use super::*;
use crate::safety::{destructive_reason, looks_destructive};

fn said(cmd: &str, cwd: &str) -> String {
    sentence(&losses(cmd, Some(cwd))).map(|(s, _)| s).unwrap_or_default()
}

fn risk(cmd: &str) -> Option<Risk> {
    sentence(&losses(cmd, Some("/tmp"))).map(|(_, r)| r)
}

#[test]
fn a_danger_word_in_a_text_is_no_danger() {
    let hit: Vec<&str> = [
        "echo \"rm\"",
        "echo rm -rf /",
        "echo 'kill the process; rm it'",
        "git commit -m 'rm the old file, kill the server'",
        "git commit -m \"Shell: a > b is no redirect\"",
        "gh pr create --title 'Remove dd' --body 'uses rm and git reset --hard'",
        "grep -rn 'rm -rf' src",
        "rg \"kill\" src | head",
        "man rm",
        "which dd",
        "ls rm",
        "cat rm.txt kill.md",
        "python3 -c 'print(1 > 2)'",
        "python3 -c \"x = 3\nif x > /1: pass\"",
        "awk '$3 > 100 {print $1}' data.txt",
        "jq '.[] | select(.n > 5)' x.json",
        "python3 - <<'EOF'\nif a > b: print('rm')\nEOF",
        "cat <<'EOF'\na > /b\nEOF",
        "git commit -m clean",
        "git commit -F - <<'EOF'\nRedirects: x > /etc/hosts asks\nEOF",
        "apt list --installed | grep remove",
        "npm run kill-port-test",
        "cargo test truncate",
    ]
    .into_iter()
    .filter(|c| looks_destructive(c))
    .collect();
    assert!(hit.is_empty(), "nothing is lost by: {hit:#?}");
}

#[test]
fn a_danger_word_where_a_program_runs_still_asks() {
    let missed: Vec<&str> = [
        "rm x",
        "/bin/rm x",
        "\\rm x",
        "'rm' x",
        "sudo rm x",
        "true && rm x",
        "ls | xargs rm",
        "find . -name x -exec rm {} \\;",
        "find . -delete",
        "bash -c 'rm x'",
        "sh -c \"kill 1\"",
        "echo $(rm x)",
        "echo \"$(rm x)\"",
        "echo `rm x`",
        "echo 'rm x' | sh",
        "eval 'rm x'",
        "ssh host 'rm -rf x'",
        "ssh host rm x",
        "docker exec c rm -rf /data",
        "busybox rm x",
        "trap 'rm x' EXIT",
        "R=rm; $R x",
        "$(echo rm) x",
        "bash <<'EOF'\nrm x\nEOF",
        "cat <<EOF\n$(rm x)\nEOF",
        "cat <<'EOF' | sh\nrm x\nEOF",
        "env X=1 rm x",
        "timeout 5 rm x",
        "nohup rm x &",
        "if true; then rm x; fi",
        "( rm x )",
        "python3 -c 'print(1)'; rm x",
        "python3 -c 'print(1 > 2)' > /etc/x",
        "echo a > /etc/hosts",
        "echo a >> /etc/hosts",
        "bash <<EOF\necho x > /etc/hosts\nEOF",
        "git -C x reset --hard",
        "git push --force-with-lease origin x",
        "git push -f",
        "git clean -fd",
        "git checkout -- .",
        "dd if=/dev/zero of=/dev/sdb",
        "mkfs.ext4 /dev/sdb1",
        "pkill firefox",
        "systemctl reboot",
        "truncate -s 0 x",
        "sudo apt-get purge x",
        "pacman -Rns x",
        "bash -c \"bash -c 'bash -c \\\"rm x\\\"'\"",
    ]
    .into_iter()
    .filter(|c| !looks_destructive(c))
    .collect();
    assert!(missed.is_empty(), "must ask: {missed:#?}");
}

#[test]
fn a_card_names_the_thing() {
    let dir = tempfile::tempdir().unwrap();
    let d = std::fs::canonicalize(dir.path()).unwrap().display().to_string();
    std::fs::write(format!("{d}/old.txt"), "12345").unwrap();
    std::fs::create_dir(format!("{d}/build")).unwrap();
    assert_eq!(said("rm old.txt", &d), format!("deletes the file {d}/old.txt"));
    assert_eq!(said("cd build && rm -rf out", &d), format!("deletes files under {d}/build/out"));
    assert_eq!(said("rm *.log", &d), format!("deletes files matching {d}/*.log"));
    assert_eq!(said("rm a b c d e", &d), format!("deletes {d}/a, {d}/b, {d}/c and 2 more"));
    assert_eq!(said("rm $X", &d), "deletes files whose names are built when it runs");
    assert_eq!(said("find build -name x -delete", &d), format!("deletes the files that match under {d}/build"));
    assert_eq!(said("echo hi > old.txt", &d), "", "a relative name asks no more than before");
    assert_eq!(said(&format!("echo hi > {d}/old.txt"), &d), format!("overwrites {d}/old.txt (existing file, 5 bytes)"));
    assert_eq!(said(&format!("echo hi >> {d}/old.txt"), &d), format!("adds to the end of {d}/old.txt (existing file, 5 bytes)"));
    assert_eq!(said(&format!("echo hi > {d}/new.txt"), &d), format!("creates the file {d}/new.txt"));
    assert_eq!(said("echo hi > $OUT", &d), "writes a file whose name is built when it runs");
    assert_eq!(said("sudo apt-get remove -y htop", &d), "removes the package htop");
    assert_eq!(said("apt purge htop vim", &d), "removes the packages htop, vim");
    assert_eq!(said("dd if=x of=/dev/sdb", &d), "writes directly to /dev/sdb");
    assert_eq!(said("mkfs.ext4 /dev/sdb1", &d), "erases what is on /dev/sdb1");
    assert_eq!(said("git reset --hard HEAD~1", &d), format!("throws away uncommitted git work in {d}"));
    assert_eq!(said("git branch -D old", &d), format!("deletes the git branch old in {d}"));
    assert_eq!(said("sudo reboot", &d), "restarts the computer: unsaved work in every program is lost");
    assert_eq!(said("pkill firefox", &d), "ends every process named firefox: unsaved work in it can be lost");
    assert_eq!(said("ssh host 'rm -rf x'", &d), "deletes files, in a command inside the command");
    assert!(said("rm old.txt; pkill x", &d).contains("; "), "every loss of the line");
    assert_eq!(said("ls -la", &d), "");
}

#[test]
fn a_kill_names_the_process_and_who_started_it() {
    let me = std::process::id();
    let name = std::fs::read_to_string("/proc/self/comm").unwrap();
    // The main thread's name: the process, not the test's thread.
    let name = std::fs::read_to_string(format!("/proc/{me}/comm")).unwrap_or(name);
    assert_eq!(said(&format!("kill -9 {me}"), "/tmp"), format!("ends process {me} ({}), not started by KAgent: unsaved work in it can be lost", name.trim()));
    assert_eq!(ends_process(999_999_999), "ends process 999999999 (no such process now)");
}

#[test]
fn the_risk_follows_the_check() {
    assert_eq!(risk("dd if=x of=/dev/sdb"), Some(Risk::Critical));
    assert_eq!(risk("rm -rf x"), Some(Risk::High));
    assert_eq!(risk("reboot"), Some(Risk::High));
    assert_eq!(risk("kill 999999999"), Some(Risk::Medium));
    assert_eq!(risk("echo x > /tmp/kagent-no-such-file-here"), Some(Risk::Low));
    assert_eq!(risk("echo x > /etc/hostname"), Some(Risk::Medium));
    assert_eq!(risk("echo x > /etc/hostname; rm y"), Some(Risk::High), "the highest of them");
}

#[test]
fn every_destructive_line_has_a_sentence_and_hidden_characters_are_written_out() {
    for cmd in ["R=rm; $R x", "$(echo rm) x", "docker exec c rm x", "trap 'rm x' EXIT", "bash <<EOF\necho x > /etc/hosts\nEOF", "echo `rm x`"] {
        assert!(destructive_reason(cmd).is_some() && !said(cmd, "/tmp").is_empty(), "{cmd}");
    }
    let odd = said("rm a\u{202e}b", "/tmp");
    assert!(odd.contains("U+202E") && !odd.contains('\u{202e}'), "{odd}");
}

/// Code of an interpreter that starts a program is a command given as a text; code that only names one is not.
#[test]
fn the_code_of_an_interpreter_that_runs_a_command_is_judged_by_its_words() {
    for cmd in [
        "python3 -c \"import os; os.system('rm -rf ~/x')\"",
        "python3 - <<'EOF'\nimport subprocess\nsubprocess.run(['rm', '-rf', '/srv/x'])\nEOF",
        "node -e \"require('child_process').execSync('rm -rf ~/x')\"",
        "perl -e 'system(\"rm -rf ~/x\")'",
    ] {
        assert_eq!(first_class(cmd), Some(Class::Delete), "{cmd}");
    }
    assert_eq!(first_class("python3 -c \"print('rm')\""), None);
}

/// Security review of 2026-12-27 (H2): a command for another shell, and a danger word behind a program this does not know.
#[test]
fn a_command_that_goes_to_another_shell_or_through_an_unknown_wrapper_asks() {
    let missed: Vec<&str> = [
        "ssh host <<'EOF'\nrm -rf /data\nEOF",
        "ssh host bash -s <<'EOF'\nrm -rf /data\nEOF",
        "ssh host <<< 'rm -rf /data'",
        "echo 'rm -rf /data' | ssh host bash",
        "cat <<'EOF' | ssh host sh\nrm -rf /data\nEOF",
        "docker exec -i web sh <<'EOF'\nrm -rf /data\nEOF",
        "sshpass -p x ssh host rm -rf /data",
        "konsole -e rm -rf ~/x",
        "xterm -e 'rm -rf ~/x'",
        "konsole -e \"bash -c 'rm -rf ~/x'\"",
        "some-wrapper --flag /bin/rm x",
        "awk 'BEGIN{system(\"rm -rf ~/x\")}'",
        "awk '{print | \"rm x\"}' list",
        "git -c alias.x='!rm -rf ~/x' x",
        "git push origin +main",
        "git push -uf origin main",
        "git -C sub push --force",
    ]
    .into_iter()
    .filter(|c| !looks_destructive(c))
    .collect();
    assert!(missed.is_empty(), "must ask: {missed:#?}");
    let hit: Vec<&str> = [
        "ssh host uptime",
        "ssh host <<'EOF'\nuptime\nEOF",
        "cat notes | ssh host 'cat > /tmp/notes'",
        "grep -rln 'rm -rf' src | xargs sed -n 1p",
        "npm run kill",
        "cargo test -- kill",
        "pytest -k shutdown",
        "man -k reboot",
        "apt-get install parted",
        "touch kill",
        "cp dd /tmp/dd-copy",
        "awk '{print $1}' kill.txt",
        "git -c user.name='A B' commit -m x",
        "git push origin main",
        "git push -u origin feature",
        "konsole -e htop",
        "make -j8 clean",
        "./gradlew build --info",
        "bash build.sh release",
        "docker compose up -d",
        "docker ps | grep web",
        "systemctl --user restart app.service",
        "for f in a b; do echo $f; done",
        "tmux new -d -s build 'make all'",
        "ffmpeg -i a.mp4 -vf 'scale=1280:-1, fps=30' b.mp4",
        "kdialog --msgbox 'kill it, rm it'",
        "some-tool --name 'the old kill switch' src/kill",
    ]
    .into_iter()
    .filter(|c| looks_destructive(c))
    .collect();
    assert!(hit.is_empty(), "nothing is lost by: {hit:#?}");
}

/// A here-string for a program that reads it as text is no reason to doubt the redirects of the line (item of 2026-12-27).
#[test]
fn a_here_string_for_a_reader_is_data() {
    for cmd in ["jq . <<< \"$x\" 2>/dev/null", "read -r a b <<< \"$x\" 2>/dev/null", "grep -c x <<< 'a > /etc/b'"] {
        assert!(!looks_destructive(cmd), "{cmd}");
    }
    for cmd in ["jq . <<< \"$x\" > /etc/x", "bash <<< 'echo x > /etc/x'", "bash <<< \"$x\" 2>/dev/null", "jq . <<< \"$(rm x)\" 2>/dev/null"] {
        assert!(looks_destructive(cmd), "{cmd}");
    }
}
