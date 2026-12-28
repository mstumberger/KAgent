//! Names against patterns for the credential boundary (token-guard.md section 2): the wildcards and braces of a shell, and a path whose
//! start is not known. More is covered than a shell would match, never less.

use std::path::{Component, Path, PathBuf};

use super::super::{lexical, resolve, Credential};

pub(super) const GLOB: [char; 4] = ['*', '?', '[', '\u{1}'];
/// Stands for what is built at run time: as `*`, and for a hidden name too.
pub(super) const ANY: &str = "\u{1}";

/// The innermost `{a,b}` or `{a..b}` of a text.
fn innermost(t: &str) -> Option<(usize, usize)> {
    t.match_indices('}').find_map(|(c, _)| t[..c].rfind('{').map(|o| (o, c)).filter(|(o, c)| t[*o..*c].contains(',') || t[*o..*c].contains("..")))
}

/// `a{b,c}d` as `abd` and `acd`; a sequence (`{a..z}`), or a list too long to write out, as a wildcard.
pub(in crate::agent::hooks::protect) fn braces(text: &str) -> Vec<String> {
    let mut out = vec![text.to_string()];
    while out.iter().any(|t| innermost(t).is_some()) {
        let mut next = Vec::new();
        for t in &out {
            match innermost(t) {
                Some((o, c)) if t[o..c].contains(',') => next.extend(t[o + 1..c].split(',').map(|part| format!("{}{part}{}", &t[..o], &t[c + 1..]))),
                Some((o, c)) => next.push(format!("{}{ANY}{}", &t[..o], &t[c + 1..])),
                None => next.push(t.clone()),
            }
        }
        if next.len() > 64 {
            let (o, c) = (text.find('{').unwrap_or(0), text.rfind('}').map_or(text.len(), |c| c + 1));
            return vec![format!("{}{ANY}{}", &text[..o], &text[c..])];
        }
        out = next;
    }
    out
}

/// A pattern as an absolute path, also with the links before its first wildcard followed.
pub(in crate::agent::hooks::protect) fn patterns(text: &str, base: &Path) -> Vec<PathBuf> {
    let written = resolve(text, base);
    let mut out = vec![written.clone()];
    let fixed: PathBuf = written.components().take_while(|c| !c.as_os_str().to_string_lossy().contains(GLOB)).collect();
    if let (Ok(real), Ok(rest)) = (std::fs::canonicalize(&fixed), written.strip_prefix(&fixed)) {
        out.push(real.join(rest));
    }
    out
}

pub(in crate::agent::hooks::protect) fn covers(pattern: &Path, path: &Path) -> bool {
    let (a, b): (Vec<Component>, Vec<Component>) = (pattern.components().collect(), path.components().collect());
    // `**` stands for any number of folders.
    if a.iter().any(|c| c.as_os_str() == "**") {
        let head = a.iter().take_while(|c| c.as_os_str() != "**").count();
        return a.len() <= b.len() + 1 && a[..head].iter().zip(&b).all(|(p, n)| part(p, n)) && a.last().zip(b.last()).is_some_and(|(p, n)| part(p, n));
    }
    a.len() == b.len() && a.iter().zip(&b).all(|(p, n)| part(p, n))
}

/// Whether a pattern covers a credential: the file, or the folder of them or something in it (`<config>/gatew*/tls.key`). A `**` right
/// before the last name says nothing of the folder: the files known in it are on the list by themselves. Nor does a name that is built whole
/// at run time (`~/"$DIR"`): it could be any folder there.
pub(super) fn covers_credential(pattern: &Path, c: &Credential) -> bool {
    if !c.folder {
        return covers(pattern, &c.path);
    }
    pattern.ancestors().enumerate().filter(|(i, a)| !a.ends_with(ANY) && (*i == 0 || !a.ends_with("**"))).any(|(_, a)| covers(a, &c.path))
}

fn part(pattern: &Component, name: &Component) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.as_os_str().to_string_lossy().chars().collect(), name.as_os_str().to_string_lossy().chars().collect());
    // A wildcard of the shell does not match a hidden name.
    !(n.first() == Some(&'.') && matches!(p.first(), Some('*' | '?' | '['))) && glob(&p, &n)
}

/// One name against one pattern; a `[...]` counts as any character (more is covered, never less).
pub(super) fn glob(p: &[char], n: &[char]) -> bool {
    match p.first() {
        None => n.is_empty(),
        Some('*' | '\u{1}') => (0..=n.len()).any(|i| glob(&p[1..], &n[i..])),
        Some('?') => !n.is_empty() && glob(&p[1..], &n[1..]),
        Some('[') if p.contains(&']') => {
            let end = p.iter().skip(2).position(|c| *c == ']').map_or(p.len(), |i| i + 3);
            !n.is_empty() && glob(&p[end.min(p.len())..], &n[1..])
        }
        Some(c) => n.first() == Some(c) && glob(&p[1..], &n[1..]),
    }
}

/// Whether nobody knows where the path starts before it runs: `$X/a/b`, `/home/$X/a/b`, another user's `~name/a/b`.
pub(super) fn unresolved(text: &str) -> bool {
    text.find(ANY).is_some_and(|i| text[i..].contains('/')) || (text.starts_with('~') && text.contains('/') && !text.starts_with("~/"))
}

/// Whether the last `depth` names of `text` are those of `path`, whatever stands before them. A folder that is a bare wildcard says nothing.
pub(super) fn ends_as(text: &str, path: &Path, depth: usize) -> bool {
    let written = lexical(Path::new(text));
    let last = |p: &Path| {
        let mut parts: Vec<PathBuf> = p.components().rev().filter(|c| matches!(c, Component::Normal(_))).take(depth).map(|c| PathBuf::from(c.as_os_str())).collect();
        parts.reverse();
        parts
    };
    let (a, b) = (last(&written), last(path));
    let says = |p: &PathBuf| {
        let p = p.to_string_lossy();
        !p.contains(GLOB) || p.chars().filter(|c| c.is_alphanumeric()).count() >= 3
    };
    a.len() == depth && b.len() == depth && a[..depth - 1].iter().all(says) && a.iter().zip(&b).all(|(p, n)| covers(p, n))
}

/// The credential a path ends in when its start is not known: `<anything>/kagent/token`.
pub(super) fn tail(text: &str, list: &[Credential], depth: usize) -> Option<Credential> {
    let inside = |c: &Credential| c.folder && Path::new(text).ancestors().skip(1).any(|a| ends_as(&a.to_string_lossy(), &c.path, depth));
    list.iter().find(|c| ends_as(text, &c.path, depth) || inside(c)).cloned()
}
