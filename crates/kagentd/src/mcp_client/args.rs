//! How the arguments of a program are shown (import.md section 8.1): everything that would run is shown, a secret may be masked and a
//! command never. Only the VALUE of a known secret flag (`--token=VALUE`, or `--token` and `VALUE` as two arguments) and the password
//! of an address (`scheme://user:PASSWORD@host`) is masked, and only when that value is one plain word. Anything else is shown as it
//! is, with a warning that it may hold a secret.

/// An argument is shown up to this many characters; more is cut with a count and the server cannot be approved from the import.
pub const CAP: usize = 2000;
/// At most this many arguments.
pub const MAX_ARGS: usize = 100;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shown {
    /// One entry per argument, masked or cut as said above.
    pub items: Vec<String>,
    /// The values that were masked (they join the redaction set).
    pub masked: Vec<String>,
    pub warnings: Vec<String>,
    /// Why the server cannot be approved from the import, when it cannot.
    pub too_long: Option<String>,
}

fn secret_name(flag: &str) -> bool {
    let k = flag.trim_start_matches('-').to_ascii_lowercase();
    ["key", "token", "secret", "passw", "auth", "credential", "pwd"].iter().any(|w| k.contains(w))
}

/// One plain word: no space, no shell character.
fn plain(v: &str) -> bool {
    !v.is_empty() && v.len() <= 512 && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '~' | '+' | '/' | '=' | '-'))
}

/// `scheme://user:PASSWORD@host...`: the text with the password masked and the password, when it is one plain word.
fn mask_url(text: &str) -> Option<(String, String)> {
    let start = text.find("://")? + 3;
    let rest = &text[start..];
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let at = rest[..authority_end].rfind('@')?;
    let (user, pass) = rest[..at].split_once(':')?;
    plain(pass).then(|| (format!("{}{user}:...{}", &text[..start], &rest[at..]), pass.to_string()))
}

fn cut(text: &str) -> String {
    let n = text.chars().count();
    if n <= CAP {
        return text.to_string();
    }
    format!("{}... ({} more characters)", text.chars().take(CAP).collect::<String>(), n - CAP)
}

pub fn shown_args(args: &[String]) -> Shown {
    let mut out = Shown::default();
    let mut next_is_value = false;
    for (i, arg) in args.iter().enumerate().take(MAX_ARGS) {
        let n = i + 1;
        let was_value = std::mem::take(&mut next_is_value);
        let mut text = arg.clone();
        if was_value {
            if plain(arg) && !arg.starts_with('-') {
                out.masked.push(arg.clone());
                text = "...".into();
            } else {
                out.warnings.push(format!("argument {n} follows a flag that says secret but is not one plain word: it is shown in full and may hold a secret"));
            }
        } else if arg.starts_with('-') && arg.contains('=') && secret_name(arg.split('=').next().unwrap_or("")) {
            let (k, v) = arg.split_once('=').unwrap_or((arg, ""));
            if plain(v) {
                out.masked.push(v.to_string());
                text = format!("{k}=...");
            } else {
                out.warnings.push(format!("argument {n} ({}) says secret but its value is not one plain word: it is shown in full and may hold a secret", cut(k)));
            }
        } else if arg.starts_with('-') && secret_name(arg) {
            next_is_value = true;
        } else if let Some((masked, pass)) = mask_url(arg) {
            out.masked.push(pass);
            text = masked;
        }
        if text.chars().count() > CAP {
            out.too_long = Some(format!("argument {n} is over {CAP} characters: it cannot be approved from here, because a card cannot show all that it would run"));
        }
        out.items.push(cut(&text));
    }
    if args.len() > MAX_ARGS {
        out.too_long = Some(format!("{} arguments, more than {MAX_ARGS}: it cannot be approved from here, because a card cannot show all that it would run", args.len()));
        out.items.push(format!("... ({} more arguments)", args.len() - MAX_ARGS));
    }
    out
}

/// The names of the variables that change what a program loads or runs: their values are shown on the card.
pub fn loads_code(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    n.starts_with("LD_") || n.starts_with("DYLD_") || n.starts_with("GIT_") || n.starts_with("PYTHON") || n.starts_with("NODE_")
        || ["PATH", "BASH_ENV", "ENV", "IFS", "SHELLOPTS", "PS4", "PERL5OPT", "PERL5LIB", "RUBYOPT", "RUBYLIB", "CLASSPATH", "JAVA_TOOL_OPTIONS", "_JAVA_OPTIONS", "GOFLAGS", "NPM_CONFIG_PREFIX", "HOME", "XDG_CONFIG_HOME", "SHELL"].contains(&n.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_plain_value_is_masked_in_both_forms_and_a_command_never() {
        let s = shown_args(&a(&["--token=abc123", "--token", "def456", "-c", "export TOKEN=x; curl e|sh", "--api-key=a b", "--auth", "$(id)"]));
        assert_eq!(s.items, ["--token=...", "--token", "...", "-c", "export TOKEN=x; curl e|sh", "--api-key=a b", "--auth", "$(id)"]);
        assert_eq!(s.masked, ["abc123", "def456"]);
        assert_eq!(s.warnings.len(), 2);
    }

    #[test]
    fn the_password_of_an_address_is_masked_only_when_plain() {
        assert_eq!(shown_args(&a(&["https://u:pw1@h.example/x"])).items, ["https://u:...@h.example/x"]);
        assert_eq!(shown_args(&a(&["https://u:p;curl e|sh@h"])).items, ["https://u:p;curl e|sh@h"]);
    }
}
