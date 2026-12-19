//! A search of the whole disk (tools.md section 5, #309): `find /`, `du /`, a recursive `grep` of `/` rarely ends within the shell's
//! time limit; the VST session ran three of them, each timed out. Read on the parsed programs (pipes, chains, `bash -c` bodies); such
//! a call asks in every mode (a card, not a refusal: the owner may want it, in the background it can finish) and is never
//! allow-listable (allow-list.md class K).

use super::programs::programs;

/// The reason on its card.
pub const REASON: &str = "searches the whole disk from /: it rarely finishes within the time limit; a search of the project or a named folder (/usr, /opt, ~) does";

/// The spellings of the root folder as a path argument.
const ROOTS: [&str; 6] = ["/", "//", "/.", "/./", "/*", "/*/"];

/// Programs that walk every folder under a path they are given.
const WALKERS: [&str; 7] = ["find", "fd", "fdfind", "du", "tree", "rg", "ag"];

fn recursive(args: &[String], letters: &str) -> bool {
    args.iter().any(|a| a == "--recursive" || a == "--dereference-recursive" || (a.starts_with('-') && !a.starts_with("--") && a[1..].chars().any(|c| letters.contains(c))))
}

/// Does the line search the whole disk?
pub fn whole_disk(cmd: &str) -> bool {
    programs(cmd).iter().any(|p| {
        let rooted = p.args.iter().any(|a| ROOTS.contains(&a.as_str()));
        rooted
            && match p.name.as_str() {
                n if WALKERS.contains(&n) => true,
                "grep" | "egrep" | "fgrep" => recursive(&p.args, "rR"),
                "ls" => recursive(&p.args, "R"),
                _ => false,
            }
    })
}

/// The reason, when the line searches the whole disk.
pub fn reason(cmd: &str) -> Option<String> {
    whole_disk(cmd).then(|| REASON.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searches_rooted_at_slash_are_whole_disk() {
        for cmd in [
            "find / -name \"carla*\" -type f 2>/dev/null | head -10",
            "find / -name \"vsthost\" -o -name \"vst~\" 2>/dev/null | head -10; find / -name \"dssi\" -type f",
            "which carla || find / -name carla -type f 2>/dev/null | head -5",
            "find // -name x",
            "find /. -name x",
            "du -sh /* 2>/dev/null | sort -h",
            "grep -rn secret /",
            "grep -R x / --include=*.conf",
            "rg carla /",
            "ls -laR /",
            "sudo find / -perm -4000",
            "bash -c 'find / -name x'",
        ] {
            assert!(whole_disk(cmd), "{cmd}");
            assert_eq!(reason(cmd).as_deref(), Some(REASON));
        }
    }

    #[test]
    fn narrower_searches_are_not() {
        for cmd in [
            "find /usr -name \"vst*\" -type f 2>/dev/null | head -20",
            "find /home/o/VST/Schranz/build -name \"*.vst3\"",
            "find . -name x",
            "find ~ -name x",
            "du -sh /var/* 2>/dev/null | sort -rh | head",
            "grep x /",
            "grep -c x /etc/hosts",
            "ls -la /",
            "echo find / -name x",
            "cat /",
        ] {
            assert!(!whole_disk(cmd), "{cmd}");
        }
    }
}
