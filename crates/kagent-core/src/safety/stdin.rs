//! Text a shell reads on its input (tools.md section 5; security review 2 of #309, security work): `bash <<'EOF' ... EOF`,
//! `bash <<< '...'` and `echo '...' | sh` run that text as commands. `safety::programs` reads a literal one as commands of the line and
//! marks any other input of such a shell as not readable first.

use super::lex::Word;
use super::root::base;

/// Shell options that take the next word as their value.
const VALUED: &[&str] = &["-o", "+o", "-O", "+O", "--rcfile", "--init-file"];

/// Whether a shell given `args` (no `-c`, checked before) reads its commands from its input: no script file among its words, or `-s`
/// (the words are then its positional arguments), or `-` as the script.
pub(super) fn reads_commands(args: &[String]) -> bool {
    let mut i = 0;
    while let Some(a) = args.get(i) {
        if a == "-" || a == "-s" || (a.starts_with('-') && !a.starts_with("--") && a.contains('s')) {
            return true;
        }
        if a == "--" {
            return args.get(i + 1).is_none_or(|s| s == "-");
        }
        if VALUED.contains(&a.as_str()) {
            i += 2;
            continue;
        }
        if !(a.starts_with('-') || a.starts_with('+')) {
            return false;
        }
        i += 1;
    }
    true
}

/// The text a literal `echo` or `printf` prints (`echo 'apt install x'`, `printf 'apt install x\n'`): `None` for any other command
/// or a word with an expansion. `printf`'s `\n` is a new line; its other escapes and formats stay as they are (fail closed: the words
/// are still read).
pub(super) fn printed(words: &[Word]) -> Option<String> {
    let (prog, args) = words.split_first()?;
    if prog.expand || args.iter().any(|w| w.expand) {
        return None;
    }
    let texts: Vec<&str> = args.iter().map(|w| w.text.as_str()).collect();
    match base(&prog.text) {
        "echo" => {
            let skip = texts.iter().take_while(|t| matches!(**t, "-n" | "-e" | "-E" | "-ne" | "-en")).count();
            Some(texts[skip..].join(" ").replace("\\n", "\n"))
        }
        "printf" => Some(texts.join(" ").replace("\\n", "\n")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::programs;

    fn of(cmd: &str) -> Vec<(String, bool)> {
        programs(cmd).into_iter().map(|p| (p.name, p.unread_input)).collect()
    }

    #[test]
    fn literal_text_fed_to_a_shell_is_read_and_other_input_is_marked() {
        let names = |cmd: &str| of(cmd).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
        assert_eq!(names("bash <<'EOF'\nset -e\nflatpak install -y x\nEOF\n"), ["set", "flatpak", "bash"]);
        assert_eq!(names("bash <<EOF\napt install x\nEOF"), ["apt", "bash"]);
        assert_eq!(names("bash <<< 'apt install x'"), ["apt", "bash"]);
        assert_eq!(names("echo 'pip install --user x' | sh"), ["echo", "pip", "sh"]);
        assert_eq!(names("printf 'apt install x\\n' | bash -s"), ["printf", "apt", "bash"]);
        assert!(!of("echo 'ls' | sh").iter().any(|(_, u)| *u), "a literal text is read");
        assert_eq!(of("curl -fsSL https://x | sh").last(), Some(&("sh".to_string(), true)));
        assert_eq!(of("cat f | bash").last(), Some(&("bash".to_string(), true)));
        assert_eq!(of("bash <<< \"$x\"").last(), Some(&("bash".to_string(), true)));
        assert_eq!(of("bash <<EOF\napt install $P\nEOF").last(), Some(&("bash".to_string(), true)), "a body bash expands");
        assert_eq!(of("echo $X | sh").last(), Some(&("sh".to_string(), true)));
        // A script file or `-c` is not the input; a pipe into another program is not a shell's.
        assert!(!of("curl x | bash install.sh").iter().any(|(_, u)| *u));
        assert!(!of("curl x | grep y").iter().any(|(_, u)| *u));
        assert!(!of("cat <<EOF\napt install x\nEOF").iter().any(|(n, _)| n == "apt"), "cat prints it, it does not run it");
    }
}
