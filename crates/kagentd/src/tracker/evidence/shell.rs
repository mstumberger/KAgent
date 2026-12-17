//! Commands (time-tracker.md section 11.2): the history files of fish, bash (only with timestamps) and zsh. A command is stored after the
//! secret removal of `run.rs`; its output and the files it touched are never read.

use super::sys::{tail, FILE_TAIL};
use super::{Ctx, Item, Outcome};

const SOURCE: &str = "shell";
const TRIVIAL: [&str; 11] = ["cd", "ls", "ll", "la", "l", "clear", "exit", "pwd", "history", "fg", "bg"];

fn keep(cmd: &str) -> bool {
    let first = cmd.split_whitespace().next().unwrap_or("");
    !first.is_empty() && !TRIVIAL.contains(&first)
}

fn item(at: i64, n: usize, cmd: &str) -> Item {
    Item::new(SOURCE, "command", format!("cmd:{at}:{n}"), at, at, cmd.trim())
}

fn push(out: &mut Vec<Item>, at: i64, cmd: &str, from: i64, to: i64) {
    if (from..to).contains(&at) && keep(cmd) {
        let n = out.iter().filter(|i| i.start == at).count();
        out.push(item(at, n, cmd));
    }
}

/// fish: `- cmd: text` then `  when: epoch` (`\n` and `\\` are escaped in the text).
pub fn parse_fish(text: &str, from: i64, to: i64) -> Vec<Item> {
    let (mut out, mut cmd) = (Vec::new(), None::<String>);
    for line in text.lines() {
        if let Some(c) = line.strip_prefix("- cmd: ") {
            cmd = Some(c.replace("\\n", " ").replace("\\\\", "\\"));
        } else if let (Some(w), Some(c)) = (line.strip_prefix("  when: "), cmd.as_deref()) {
            if let Ok(at) = w.trim().parse::<i64>() {
                push(&mut out, at, c, from, to);
            }
            cmd = None;
        }
    }
    out
}

/// bash with `HISTTIMEFORMAT`: `#epoch` and then the command lines. `None` when the file has no `#epoch` line at all.
pub fn parse_bash(text: &str, from: i64, to: i64) -> Option<Vec<Item>> {
    let (mut out, mut at, mut any) = (Vec::new(), None::<i64>, false);
    for line in text.lines() {
        if let Some(t) = line.strip_prefix('#').and_then(|t| t.trim().parse::<i64>().ok()).filter(|t| *t > 100_000) {
            (at, any) = (Some(t), true);
        } else if let Some(t) = at {
            push(&mut out, t, line, from, to);
        }
    }
    any.then_some(out)
}

/// zsh extended history: `: epoch:duration;command`. `None` when no line has that shape.
pub fn parse_zsh(text: &str, from: i64, to: i64) -> Option<Vec<Item>> {
    let (mut out, mut any) = (Vec::new(), false);
    for line in text.lines() {
        let Some(rest) = line.strip_prefix(": ") else { continue };
        let Some((head, cmd)) = rest.split_once(';') else { continue };
        let Some(at) = head.split(':').next().and_then(|t| t.trim().parse::<i64>().ok()) else { continue };
        any = true;
        push(&mut out, at, cmd, from, to);
    }
    any.then_some(out)
}

pub async fn collect(ctx: &Ctx<'_>) -> Outcome {
    let (mut items, mut read, mut notes) = (Vec::new(), 0, Vec::new());
    let fish = ctx.sys.at(".local/share/fish/fish_history");
    if fish.is_file() {
        match tail(&fish, FILE_TAIL) {
            Ok(t) => {
                items.extend(parse_fish(&t, ctx.from, ctx.to));
                read += 1;
            }
            Err(e) => notes.push(e),
        }
    }
    for (rel, bash) in [(".bash_history", true), (".zsh_history", false)] {
        let path = ctx.sys.at(rel);
        if !path.is_file() {
            continue;
        }
        match tail(&path, FILE_TAIL) {
            Ok(t) => match if bash { parse_bash(&t, ctx.from, ctx.to) } else { parse_zsh(&t, ctx.from, ctx.to) } {
                Some(found) => {
                    items.extend(found);
                    read += 1;
                }
                None => notes.push(if bash { "~/.bash_history has no timestamps (set HISTTIMEFORMAT)".to_string() } else { "~/.zsh_history is not in the extended format (setopt EXTENDED_HISTORY)".to_string() }),
            },
            Err(e) => notes.push(e),
        }
    }
    if read == 0 {
        return Outcome::Unavailable(if notes.is_empty() { "no history file found (fish, bash or zsh)".into() } else { notes.join("; ") });
    }
    items.sort_by_key(|i| i.start);
    Outcome::Items(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracker::evidence::sys::Sys;
    use crate::tracker::settings::TrackerSection;

    #[test]
    fn fish_history_with_times_and_escapes() {
        // Recorded shape: the layout of fish_history, invented commands.
        let t = "- cmd: cargo test -p kagentd\n  when: 1000100\n- cmd: ls -la\n  when: 1000110\n- cmd: echo one\\ntwo\n  when: 1000120\n  paths:\n    - /tmp/x\n- cmd: git status\n  when: 5\n";
        let items = parse_fish(t, 1_000_000, 1_086_400);
        assert_eq!(items.iter().map(|i| (i.start, i.title.as_str())).collect::<Vec<_>>(), [(1_000_100, "cargo test -p kagentd"), (1_000_120, "echo one two")], "ls is trivial, the old one is another day");
    }

    #[test]
    fn bash_needs_timestamps() {
        let t = "#1000100\ncargo build\n#1000200\ngit log --oneline\ngit diff\n";
        let items = parse_bash(t, 1_000_000, 1_086_400).unwrap();
        assert_eq!(items.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["cargo build", "git log --oneline", "git diff"]);
        assert_eq!(items[1].key, "cmd:1000200:0");
        assert_eq!(items[2].key, "cmd:1000200:1");
        assert!(parse_bash("cargo build\ngit log\n", 0, i64::MAX).is_none());
    }

    #[test]
    fn zsh_extended_history() {
        let items = parse_zsh(": 1000100:0;npm test\n: 1000200:3;docker ps\nplain line\n", 1_000_000, 1_086_400).unwrap();
        assert_eq!(items.len(), 2);
        assert!(parse_zsh("npm test\n", 0, i64::MAX).is_none());
    }

    #[tokio::test]
    async fn the_collector_reads_the_files_in_the_home_and_names_what_it_cannot() {
        let dir = tempfile::tempdir().unwrap();
        let sys = Sys { home: dir.path().into(), path: None, timeout: std::time::Duration::from_secs(1) };
        let cfg = TrackerSection::default();
        let ctx = Ctx { sys: &sys, cfg: &cfg, from: 1_000_000, to: 1_086_400 };
        assert!(matches!(collect(&ctx).await, Outcome::Unavailable(m) if m.contains("no history file")), "nothing there is not zero");
        std::fs::write(dir.path().join(".bash_history"), "cargo build\n").unwrap();
        assert!(matches!(collect(&ctx).await, Outcome::Unavailable(m) if m.contains("HISTTIMEFORMAT")));
        std::fs::create_dir_all(dir.path().join(".local/share/fish")).unwrap();
        std::fs::write(dir.path().join(".local/share/fish/fish_history"), "- cmd: make\n  when: 1000100\n").unwrap();
        let Outcome::Items(items) = collect(&ctx).await else { panic!("available") };
        assert_eq!(items.len(), 1);
        // A file that is there and has nothing for the day is a found zero, not "not available".
        let later = Ctx { from: 2_000_000, to: 2_086_400, ..ctx };
        assert!(matches!(collect(&later).await, Outcome::Items(v) if v.is_empty()));
    }
}
