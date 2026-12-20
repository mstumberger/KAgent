//! Reading Rust source for the walk of `tests_reach.rs`: which files are built into the program (followed from the crate's root through
//! its `mod` declarations, leaving out every module declared `#[cfg(test)]`, whatever its file is called), the code with comments,
//! strings and `#[cfg(test)]` items blanked out, and the functions of that code one by one.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

static MOD_DECL: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"((?:#\[[^\]]*\]\s*)*)(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;").unwrap());
static PATH_ATTR: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r#"#\[path\s*=\s*"([^"]+)"\]"#).unwrap());
static FN_HEAD: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\bfn\s+(\w+)").unwrap());

/// The source with comments and the inside of string and character literals turned into spaces (newlines kept), so a word in a
/// comment or a string is not code, and every byte stays where it was.
pub fn mask(src: &str) -> String {
    let b = src.as_bytes();
    let mut o = b.to_vec();
    let blank = |o: &mut Vec<u8>, from: usize, to: usize| {
        for c in &mut o[from..to.min(b.len())] {
            if *c != b'\n' {
                *c = b' ';
            }
        }
    };
    let ident = |i: usize| i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
    let mut i = 0;
    while i < b.len() {
        if b[i..].starts_with(b"//") {
            let end = src[i..].find('\n').map_or(b.len(), |n| i + n);
            blank(&mut o, i, end);
            i = end;
        } else if b[i..].starts_with(b"/*") {
            let end = src[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 2);
            blank(&mut o, i, end);
            i = end;
        } else if !ident(i) && (b[i] == b'r' || b[i..].starts_with(b"br")) && raw_open(&b[i..]).is_some() {
            let (open, hashes) = raw_open(&b[i..]).unwrap_or_default();
            let close = format!("\"{}", "#".repeat(hashes));
            let end = src[i + open..].find(&close).map_or(b.len(), |n| i + open + n);
            blank(&mut o, i + open, end);
            i = end + close.len();
        } else if b[i] == b'"' {
            let mut j = i + 1;
            while j < b.len() && b[j] != b'"' {
                j += if b[j] == b'\\' { 2 } else { 1 };
            }
            blank(&mut o, i + 1, j);
            i = j + 1;
        } else if b[i] == b'\'' {
            i = match char_end(&b[i..]) {
                Some(n) => {
                    blank(&mut o, i + 1, i + n - 1);
                    i + n
                }
                None => i + 1,
            };
        } else {
            i += 1;
        }
    }
    String::from_utf8_lossy(&o).into_owned()
}

/// `r"`, `r#"`, `br##"`...: the length of the opening and the number of `#`.
fn raw_open(b: &[u8]) -> Option<(usize, usize)> {
    let start = if b.starts_with(b"br") { 2 } else { 1 };
    let hashes = b[start..].iter().take_while(|c| **c == b'#').count();
    (b.get(start + hashes) == Some(&b'"')).then_some((start + hashes + 1, hashes))
}

/// The length of a character literal at the start (`'a'`, `'\n'`, `'é'`), or `None` for a lifetime.
fn char_end(b: &[u8]) -> Option<usize> {
    if b.get(1) == Some(&b'\\') {
        return b[2..].iter().position(|c| *c == b'\'').map(|n| n + 3);
    }
    let lead = *b.get(1)?;
    let len = match lead {
        0..=0x7f => 1,
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        _ => 4,
    };
    (b.get(1 + len) == Some(&b'\'')).then_some(len + 2)
}

/// The end (after the `}`) of the block that opens at `open`.
pub fn block_end(m: &[u8], open: usize) -> usize {
    let mut depth = 0usize;
    for (j, c) in m.iter().enumerate().skip(open) {
        match c {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return j + 1;
                }
            }
            _ => {}
        }
    }
    m.len()
}

/// Where the item that starts at `from` ends: at its `;`, or after its block when a `{` comes first (outside `(` and `[`).
fn item_end(m: &[u8], from: usize) -> usize {
    let mut depth = 0i32;
    for (j, c) in m.iter().enumerate().skip(from) {
        match c {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b';' if depth == 0 => return j + 1,
            b'{' if depth == 0 => return block_end(m, j),
            _ => {}
        }
    }
    m.len()
}

/// Masked code with every `#[cfg(test)]` item blanked (a test module inline or declared, a test helper), wherever it stands in the
/// file: production code after it is kept.
pub fn strip_test(masked: &str) -> String {
    let m = masked.as_bytes();
    let mut o = m.to_vec();
    let mut from = 0;
    while let Some(n) = masked[from..].find("#[cfg(test)]") {
        let at = from + n;
        let end = item_end(m, at + "#[cfg(test)]".len());
        for c in &mut o[at..end] {
            if *c != b'\n' {
                *c = b' ';
            }
        }
        from = end;
    }
    String::from_utf8_lossy(&o).into_owned()
}

/// The files of the modules `file` declares that are built into the program: `mod x;` and `#[path = "..."] mod x;`, not those under
/// `#[cfg(test)]`.
pub fn production_children(file: &Path, src: &str) -> Vec<PathBuf> {
    let code = strip_test(&mask(src));
    let here = file.parent().unwrap();
    let is_root = matches!(file.file_name().and_then(|n| n.to_str()), Some("mod.rs" | "main.rs" | "lib.rs"));
    let dir = if is_root { here.to_path_buf() } else { file.with_extension("") };
    let mut out = Vec::new();
    for c in MOD_DECL.captures_iter(&code) {
        let whole = c.get(0).unwrap();
        // The attributes are read from the source: the mask blanked the string of `#[path]`.
        let attrs = &src[whole.start()..whole.start() + c[1].len()];
        let name = &c[2];
        let candidates = match PATH_ATTR.captures(attrs) {
            Some(p) => vec![here.join(&p[1])],
            None => vec![dir.join(format!("{name}.rs")), dir.join(name).join("mod.rs")],
        };
        let found = candidates.iter().find(|p| p.is_file()).unwrap_or_else(|| panic!("{} declares `mod {name}` but none of {candidates:?} is there", file.display()));
        out.push(found.clone());
    }
    out
}

/// Every file built into the crate whose root is `root` (`main.rs` or `lib.rs`), found through its module declarations.
pub fn production_files(root: &Path) -> Vec<PathBuf> {
    let mut seen = Vec::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(f) = todo.pop() {
        if seen.contains(&f) {
            continue;
        }
        let src = std::fs::read_to_string(&f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        todo.extend(production_children(&f, &src));
        seen.push(f);
    }
    seen.sort();
    seen
}

/// The functions of production code: `(name, body)`, the body from its `{`; a function inside another is in both. What stands outside
/// every function comes last, named `(outside a function)`.
pub fn functions(code: &str) -> Vec<(String, String)> {
    let m = code.as_bytes();
    let mut out = Vec::new();
    let mut outside = m.to_vec();
    for c in FN_HEAD.captures_iter(code) {
        let (start, after) = (c.get(0).unwrap().start(), c.get(0).unwrap().end());
        let end = item_end(m, after);
        // A declaration without a body (in a trait, or extern) ends at its `;`.
        let Some(open) = code[after..end].find('{').map(|n| after + n) else { continue };
        out.push((c[1].to_string(), code[open..end].to_string()));
        // Its name and signature are not a use: the whole function leaves what stands outside.
        for b in &mut outside[start..end] {
            *b = b' ';
        }
    }
    out.push(("(outside a function)".to_string(), String::from_utf8_lossy(&outside).into_owned()));
    out
}

/// Whether `code` uses `word`: a word that starts with a letter must not be the end of a longer name (`sysroot_of(` is not `root_of(`).
pub fn uses(code: &str, word: &str) -> bool {
    let starts_ident = word.as_bytes()[0].is_ascii_alphanumeric();
    code.match_indices(word).any(|(i, _)| !starts_ident || i == 0 || !matches!(code.as_bytes()[i - 1], b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_'))
}
