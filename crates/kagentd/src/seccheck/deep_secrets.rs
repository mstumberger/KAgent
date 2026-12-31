//! Which lines of a repository a model of a deep audit never sees (security-checks.md section 21.3, rule A2; security work). Stricter than
//! the code check of section 16, whose patterns run first: here a false hit costs one line of code, and a missed one costs a secret.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use regex::Regex;

use super::code_files::secret_name;
use super::code_patterns::{example, scan};

/// What stands in the place of a line that holds a secret.
pub const LEFT_OUT: &str = "[KAgent left this line out: it looks like a secret]";
/// A value shorter than this is in other lines by chance; so is an example word shorter than `EXAMPLE_MIN`.
const VALUE_MIN: usize = 8;
const EXAMPLE_MIN: usize = 16;
/// How far after the header of a private key its material is looked for.
const KEY_LINES: usize = 200;

/// A file that is not readable at all: the code check's notion of key material, and what usually holds nothing but credentials.
pub fn key_material(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    let name = path.rsplit('/').next().unwrap_or(&path);
    secret_name(&path)
        || name.starts_with(".env")
        || [".key", ".p8", ".pfx", ".keystore", ".kdbx", ".env", ".ppk", "kubeconfig", "serviceaccountkey.json"].iter().any(|e| name.ends_with(e))
        || ["id_ecdsa", "id_dsa", ".npmrc", ".pypirc", ".netrc", ".pgpass", ".htpasswd", "credentials", "credentials.json", "credentials.csv", "credentials.yml", "credentials.yaml", ".git-credentials", ".my.cnf"].contains(&name)
        || path.ends_with(".kube/config")
}

fn extension(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').map_or("", |(_, e)| e)
}

/// A program's source, where a value always stands in quotes. Every other file, one without an ending too, can hold a value without them.
fn source_code(path: &str) -> bool {
    [
        "rs", "py", "js", "jsx", "mjs", "cjs", "ts", "tsx", "vue", "svelte", "go", "java", "kt", "kts", "scala", "groovy", "c", "h", "cc", "cpp", "hpp", "cs", "fs", "vb", "rb", "erb", "php", "pl", "pm", "lua", "swift", "m", "mm",
        "dart", "ex", "exs", "erl", "hs", "clj", "sql", "html", "htm", "css", "scss", "less",
    ]
    .contains(&extension(path).to_ascii_lowercase().as_str())
}

fn prose(path: &str) -> bool {
    ["md", "markdown", "txt", "rst", "adoc"].contains(&extension(path).to_ascii_lowercase().as_str())
}

struct Shapes {
    /// A value in quotes given to a name that says it is a secret, as an assignment, a comparison or the next argument.
    literal: Regex,
    /// `<password>value</password>`.
    tag: Regex,
    /// A value without quotes, outside source code.
    bare: Regex,
    /// `ENV NAME value` and `--password value`, outside source code.
    spaced: Regex,
    /// A key by a name that says so less clearly, in any file: only a long value.
    key_data: Regex,
    /// The password of an address, in every file.
    address: Regex,
    /// The header of a private key, as it is and in base64.
    header: Regex,
    material: Regex,
    /// Nothing but the name of a variable.
    variable: Regex,
}

fn shapes() -> &'static Shapes {
    static P: OnceLock<Shapes> = OnceLock::new();
    P.get_or_init(|| {
        const WORDS: &str = r"password|passwd|passphrase|passcode|pwd|secret|token|api[_\-]?key|access[_\-]?key|private[_\-]?key|db_?pass";
        // `pass` alone is a word here, never a part of one such as passenger.
        let name = format!(r"([a-z0-9_.\-]*(?:(?:{WORDS})[a-z0-9_.\-]*|pass(?:[_.\-0-9][a-z0-9_.\-]*)?))");
        let quoted = |q: &str| format!(r"{q}(?:\\.|[^{q}\\]){{4,}}{q}|{q}[^{q}]{{4,}}{q}");
        let value = [quoted("\""), quoted("'"), quoted("`")].join("|");
        let re = |p: String| Regex::new(&format!("(?i){p}")).expect("a fixed pattern");
        Shapes {
            literal: re(format!(r#"{name}["'`]?[\])]?(?:\s*(?::[^=\n"'`]{{0,30}})?(?:=>|:=|!?={{1,3}}|:|,)|\s+value\s*=)\s*[a-z]{{0,2}}(?:""|'')?({value})"#)),
            tag: re(format!(r"<(?:[a-z0-9]+:)?{name}(?:\s[^<>]*)?>(?:<!\[CDATA\[)?([^<]{{4,}})</")),
            bare: re(format!(r#"(?:^|[^a-z0-9_.\-])([a-z0-9_.\-]*(?:(?:pass|{WORDS})[a-z0-9_.\-]*|key-data|\.key))["'`*]{{0,3}}\s*[=:]\s*(\S{{4,}})"#)),
            spaced: re(format!(r"(?:^\s*ENV\s+|--){name}\s+(\S{{4,}})")),
            key_data: re(r#"([a-z0-9_.\-]*(?:key-data|\.key))["'`]?\s*[=:]\s*["'`]?([a-z0-9+/=_\-]{32,})"#.into()),
            address: re(r#"(\b[a-z][a-z0-9+.\-]*)://[^\s/:@"'`]*:([^\s/"'`]+)@"#.into()),
            header: Regex::new("-----BEGIN [A-Z ]*PRIVATE KEY|LS0tLS1CRUdJTi").expect("a fixed pattern"),
            material: Regex::new(r"[A-Za-z0-9+/]{32,}").expect("a fixed pattern"),
            variable: Regex::new(r"^\$(?:\{[A-Za-z_][A-Za-z0-9_]*\}|[A-Z_]+)$").expect("a fixed pattern"),
        }
    })
}

/// A value found by the name beside it.
struct Told<'a> {
    name: &'a str,
    value: &'a str,
    quoted: bool,
}

fn told<'a>(line: &'a str, path: &str) -> Vec<Told<'a>> {
    let p = shapes();
    let of = |re: &Regex, quoted: bool| -> Vec<Told<'a>> {
        let one = |c: regex::Captures<'a>| Some(Told { name: c.get(1)?.as_str(), value: c.get(2)?.as_str().trim_matches(['"', '\'', '`', ',', ';']), quoted });
        re.captures_iter(line).filter_map(one).collect()
    };
    let mut out: Vec<Told<'a>> = [&p.literal, &p.tag, &p.key_data].into_iter().flat_map(|re| of(re, true)).collect();
    // The name of a variable is no secret, and says that there is none.
    let real = |t: &Told<'_>| !p.variable.is_match(t.value);
    out.extend(of(&p.address, true).into_iter().filter(real));
    if !source_code(path) {
        out.extend([&p.bare, &p.spaced].into_iter().flat_map(|re| of(re, false)).filter(real));
    }
    out
}

/// Whether the value of a telling name is looked for in every other line too. Not what is plainly no secret: a word such as
/// `access_token` or `application/json` would take every line that speaks of it from the audit. Its own line is left out all the same.
fn worth_knowing(t: &Told<'_>, path: &str) -> bool {
    let (name, v) = (t.name.to_ascii_lowercase(), t.value);
    let about = ["url", "uri", "path", "file", "name", "field", "type", "header", "label", "title", "hint", "message", "error"].iter().any(|e| name.ends_with(e));
    let enough = if example(v) { EXAMPLE_MIN } else { VALUE_MIN };
    let small = v.chars().all(|c| c.is_ascii_lowercase() || "_-./ ".contains(c));
    let names_one = small && v.contains(['_', '-', '.', ' ']) && ["password", "secret", "token", "key"].iter().any(|w| v.contains(w));
    let prose_word = !t.quoted && prose(path) && v.chars().all(|c| c.is_alphabetic() || ",.;:".contains(c));
    v.len() >= enough && !about && !names_one && !prose_word && !(small && v.contains('/')) && !v.contains("://")
}

/// The values found in one file, so the same value is known where it stands with no telling name.
pub fn values(text: &str, path: &str, into: &mut BTreeSet<String>) {
    for hit in scan(text, path) {
        let enough = if example(&hit.value) { EXAMPLE_MIN } else { VALUE_MIN };
        if hit.kind == "private key" {
            into.extend(text[hit.range].lines().map(str::trim).filter(|l| l.len() >= 32 && !l.starts_with("-----")).map(str::to_string));
        } else if hit.value.len() >= enough {
            into.insert(hit.value);
        }
    }
    for line in text.split('\n') {
        into.extend(told(line, path).iter().filter(|t| worth_knowing(t, path)).map(|t| t.value.to_string()));
    }
}

/// The lines of `text` (the file `path`, without hidden characters) as a model may see them: as many as there are, `None` for one with
/// a secret.
pub fn without_secrets<'a>(text: &'a str, path: &str, values: &BTreeSet<String>) -> Vec<Option<&'a str>> {
    let p = shapes();
    let mut hits: Vec<(usize, usize)> = scan(text, path).into_iter().map(|h| (h.range.start, h.range.end)).collect();
    hits.sort_unstable();
    let (mut at, mut next, mut reach, mut after_header) = (0, 0, 0, 0);
    text.split('\n')
        .map(|line| {
            let end = at + line.len();
            while next < hits.len() && hits[next].0 <= end {
                reach = reach.max(hits[next].1);
                next += 1;
            }
            // A hit that ended before this line began does not touch it.
            let touched = reach > at;
            at = end + 1;
            let header = p.header.is_match(line);
            if header {
                after_header = KEY_LINES;
            }
            let key = after_header > 0 && (header || p.material.is_match(line));
            after_header = if line.contains("-----END ") { 0 } else { after_header.saturating_sub(1) };
            let secret = touched || key || !told(line, path).is_empty() || values.iter().any(|v| line.contains(v.as_str()));
            (!secret).then_some(line)
        })
        .collect()
}
