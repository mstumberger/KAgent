//! The written forms of a secret that `secrets::scrub` does not know (workflows.md section 33.4, security work). For the export only:
//! memory and recordings keep their own rule.

use std::sync::OnceLock;

use kagent_core::secrets::REMOVED;
use regex::{Captures, Regex};

use super::urls;

static RULES: OnceLock<Vec<(Regex, String)>> = OnceLock::new();

/// A name that says its value is a secret, as it stands inside a longer name (`DB_PASSWORD`, `clientSecret`).
const NAMES: &str = "password|passwd|passphrase|pwd|token|secret|api[_-]?key|private[_-]?key|credential|authorization|cookie";
/// The names of a flag whose value is a secret.
const FLAGS: &str = "password|passwd|passphrase|pwd|token|secret|key|credential|cookie|authorization";
/// The names whose unquoted value may hold spaces.
const PASSWORDS: &str = "password|passwd|passphrase|pwd";

/// A value in quotes, up to its closing quote: escaped JSON (`\"...\"`), double, single and back quotes.
const QUOTED: &str = r#"(?:\\"[^"\n]*?\\"|"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'|`[^`\n]*`)"#;
/// `user:password` after `-u` or `--user`, quoted or not.
const USER_AND_PASSWORD: &str = r#""[^"\n]*:[^"\n]*"|'[^'\n]*:[^'\n]*'|[^\s:"']*[^\s:"'0-9][^\s:"']*:[^\s"']+"#;
/// What may stand between a name and its separator: the end of a quoted key, of a markdown mark or of an index.
const CLOSING: &str = r#"(?:[\\"'`*\]]|%22)*"#;
/// The separator of a name and its value; a type may stand before the `=` (`password: str = ...`).
const SEPARATOR: &str = r"(?::[ \t]*[&*]?[A-Za-z_][A-Za-z0-9_.<>\[\]|?]*[ \t]*=|:=|==|=>|=|:|%3D|%3A)";

fn rules() -> &'static [(Regex, String)] {
    RULES.get_or_init(|| {
        let rule = |pattern: String, with: String| (Regex::new(&pattern).expect("a valid pattern"), with);
        vec![
            // The user part of an address that has no password (`urls` has the rest).
            rule(r#"([A-Za-z][A-Za-z0-9+.-]*://)[^/\s"'<>]*@"#.into(), format!("${{1}}{REMOVED}@")),
            rule(r"\b(?:glpat-[A-Za-z0-9_-]{8,}|github_pat_[A-Za-z0-9_]{8,}|gh[opsur]_[A-Za-z0-9]{8,}|AIza[A-Za-z0-9_-]{20,})".into(), REMOVED.into()),
            // The header of an address with whatever scheme it names.
            rule(r#"(?i)\bauthorization[\\"'`*]*\s*[:=]\s*[\\"'`*]*[A-Za-z][A-Za-z0-9_-]*[ \t]+[^\s"'`\\]+"#.into(), REMOVED.into()),
            rule(r"(?i)\bbearer\s+\S+".into(), REMOVED.into()),
            rule(r#"(?i)\b(?:set-)?cookie[\\"'`*]*\s*:[ \t]*[\\"']*[^=\s"'\\]+=[^\n"'\\]+"#.into(), REMOVED.into()),
            // `pass` as a whole part of a name: `DB_PASS=...`, `pass: ...`, not `compass`.
            rule(format!(r#"(?im)(^|[^a-z0-9])pass(?:[_-][a-z0-9_-]*)?{CLOSING}\s*{SEPARATOR}\s*(?:{QUOTED}|\S{{4,}})"#), format!("${{1}}{REMOVED}")),
            // `curl -u user:password` and `--user user:password`; two numbers are a user and group.
            rule(format!(r#"(\bcurl\b[^\n]*?[ \t]-u[ \t]*|--user(?:[ \t]+|=))(?:{USER_AND_PASSWORD})"#), format!("${{1}}{REMOVED}")),
            // `<password>...</password>`.
            rule(format!(r"(?i)<[a-z0-9_:.-]*(?:{NAMES})[a-z0-9_:.-]*(?:\s[^<>\n]*)?>[^<]*[^<\s][^<]*</[a-z0-9_:.-]*>"), REMOVED.into()),
            // A flag of a command and the word, or the quoted text, after it.
            rule(format!(r"(?i)--[a-z0-9_-]*(?:{FLAGS})(?:\s+(?:{QUOTED}|[^\s-]\S*)|={QUOTED})"), REMOVED.into()),
            // The password names: an unquoted value is the rest of the line.
            rule(format!(r#"(?i)(?:{PASSWORDS})[a-z0-9_-]*{CLOSING}\s*{SEPARATOR}[ \t]*(?:{QUOTED}[^\s,;)}}\]&<>"'`\\]*|[^\s"'`\\\[|>]\S{{3,}}(?:[ \t]+[^\s"'`&<>\\]+)*)"#), REMOVED.into()),
        ]
    })
}

/// A name and its value: `DB_PASSWORD=...`, `SECRET_KEY_BASE: ...`, `{\"password\":\"...\"}`, `?access_token=...`. A count under a
/// token name (`inputTokens: 1200`, `max_tokens=4096`) stays.
fn without_named(text: &str) -> String {
    static NAMED: OnceLock<Regex> = OnceLock::new();
    let named_value = NAMED.get_or_init(|| {
        let pattern = format!(r#"(?i)([a-z0-9_-]*?)((?:{NAMES})[a-z0-9_-]*){CLOSING}\s*{SEPARATOR}\s*({QUOTED}[^\s,;)}}\]&<>"'`\\]*|\S{{4,}})"#);
        Regex::new(&pattern).expect("a valid pattern")
    });
    let replaced = named_value.replace_all(text, |c: &Captures| {
        let value = c[3].trim_matches(|x: char| !x.is_ascii_alphanumeric());
        let count = !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) && named(&format!("{}{}", &c[1], &c[2])) == Named::Token;
        if count {
            c[0].to_string()
        } else {
            format!("{}{REMOVED}", &c[1])
        }
    });
    replaced.into_owned()
}

/// `{"name": "DB_PASSWORD", "value": "..."}` as text, in either order, the two on one line or on two.
fn without_pairs(text: &str) -> String {
    static PAIRS: OnceLock<[Regex; 2]> = OnceLock::new();
    let pairs = PAIRS.get_or_init(|| {
        let name = format!(r#"(?:name|key)[\\"']*[ \t]*:\s*[\\"']*[A-Za-z0-9_.-]*(?:{NAMES}|_pass\b)[A-Za-z0-9_.-]*[\\"']*"#);
        let value = format!(r#"value[\\"']*[ \t]*:\s*(?:{QUOTED}|[^\s,}}\]\\"']+)"#);
        let between = r#"(?:\s*,\s*|[ \t]*\r?\n[ \t]*)[\\"']*"#;
        [format!("(?i){name}{between}{value}"), format!("(?i){value}{between}{name}")].map(|p| Regex::new(&p).expect("a valid pattern"))
    });
    pairs.iter().fold(text.to_string(), |out, p| p.replace_all(&out, REMOVED).into_owned())
}

/// The YAML block form: a name, `|` or `>`, and the value on the deeper lines under it.
fn without_blocks(text: &str) -> String {
    static HEADER: OnceLock<Regex> = OnceLock::new();
    let header = HEADER.get_or_init(|| {
        let pattern = format!(r#"(?i)^([ \t]*(?:- )?)[^\n]*?(?:{NAMES})[a-z0-9_-]*["']?[ \t]*:[ \t]*[|>][0-9+-]*[ \t]*\r?\n?$"#);
        Regex::new(&pattern).expect("a valid pattern")
    });
    let mut out = String::with_capacity(text.len());
    // The indentation of the open block, and whether it has shown its marker.
    let mut block: Option<(usize, bool)> = None;
    for line in text.split_inclusive('\n') {
        if let Some((indent, marked)) = block {
            let deeper = line.len() - line.trim_start_matches([' ', '\t']).len() > indent;
            if line.trim().is_empty() || deeper {
                if !marked && !line.trim().is_empty() {
                    out.push_str(REMOVED);
                    out.push('\n');
                    block = Some((indent, true));
                }
                continue;
            }
        }
        out.push_str(line);
        block = header.captures(line).map(|c| (c[1].len(), false));
    }
    out
}

/// `text` without the written forms.
pub fn without(text: &str) -> String {
    let mut out = without_pairs(&without_blocks(&urls::without(&without_home(text))));
    for (pattern, with) in rules() {
        if pattern.is_match(&out) {
            out = pattern.replace_all(&out, with.as_str()).into_owned();
        }
    }
    without_named(&out)
}

/// A home folder becomes `~`: the login name is the owner's.
fn without_home(text: &str) -> String {
    static HOMES: OnceLock<Regex> = OnceLock::new();
    let mut out = text.to_string();
    if let Some(home) = dirs::home_dir().filter(|h| h.components().count() > 1) {
        out = out.replace(home.to_string_lossy().as_ref(), "~");
    }
    HOMES.get_or_init(|| Regex::new(r"(?:/var)?/home/[A-Za-z0-9._-]+").expect("a valid pattern")).replace_all(&out, "~").into_owned()
}

fn flag() -> &'static Regex {
    static FLAG: OnceLock<Regex> = OnceLock::new();
    FLAG.get_or_init(|| Regex::new(&format!(r"(?i)^(--?[^=\s]*(?:{FLAGS}))(=.+)?$")).expect("a valid pattern"))
}

/// Whether the argument `word` is a flag whose value is the next argument.
pub fn is_flag(word: &str) -> bool {
    flag().captures(word).is_some_and(|c| c.get(2).is_none())
}

/// `--name=value` of such a flag without its value.
pub fn flag_with_value(word: &str) -> Option<String> {
    flag().captures(word).filter(|c| c.get(2).is_some()).map(|c| format!("{}={REMOVED}", &c[1]))
}

/// What the name of a key says about its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Named {
    Plain,
    /// The name holds `token` and does not end in it (`inputTokens`): a number or a boolean under it is a count or a flag.
    Token,
    Secret,
}

/// A key is judged by its normalised name: lower case, without `_` and `-`.
pub fn named(key: &str) -> Named {
    let name: String = key.chars().filter(|c| !matches!(c, '_' | '-')).collect::<String>().to_lowercase();
    let secret = ["password", "passwd", "passphrase", "pwd", "secret", "apikey", "privatekey", "credential", "authorization", "cookie"];
    let pass = key.to_lowercase().split(['_', '-']).any(|part| part == "pass");
    if pass || secret.iter().any(|n| name.contains(n)) || name.ends_with("token") {
        Named::Secret
    } else if name.contains("token") {
        Named::Token
    } else {
        Named::Plain
    }
}
