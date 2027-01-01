//! One `Authentication-Results` header (RFC 8601), read strictly (mail-watch.md section 5 rule 3): the server that wrote it, its `dmarc`
//! result and the `header.from` of that result. Anything this reader does not understand is no proof; it never guesses.

/// What one header says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Results {
    /// The name the server gives itself, in lower case.
    pub server: String,
    /// The result of the method `dmarc` with its `header.from`, both in lower case; none: the header has no such method.
    pub dmarc: Option<(String, Option<String>)>,
}

/// The value without comments: text in round brackets, which may nest, outside a quoted string. None: a bracket or a quote is left open.
fn without_comments(value: &str) -> Option<String> {
    let (mut out, mut depth, mut quoted, mut escaped) = (String::with_capacity(value.len()), 0usize, false, false);
    for c in value.chars() {
        if escaped {
            escaped = false;
            if depth == 0 {
                out.push(c);
            }
            continue;
        }
        match c {
            '\\' if quoted || depth > 0 => {
                escaped = true;
                if depth == 0 {
                    out.push(c);
                }
            }
            '"' if depth == 0 => {
                quoted = !quoted;
                out.push(c);
            }
            '(' if !quoted => depth += 1,
            ')' if !quoted && depth > 0 => {
                depth -= 1;
                out.push(' ');
            }
            ')' if !quoted => return None,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    (depth == 0 && !quoted && !escaped).then_some(out)
}

/// The parts between `;` that are outside a quoted string.
fn parts(value: &str) -> Vec<String> {
    let (mut all, mut now, mut quoted, mut escaped) = (Vec::new(), String::new(), false, false);
    for c in value.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ';' if !quoted => {
                all.push(std::mem::take(&mut now));
                continue;
            }
            _ => {}
        }
        now.push(c);
    }
    all.push(now);
    all
}

/// A word of a result: letters, digits and the few marks a host name or a result has. A quoted value is not accepted.
fn word(text: &str) -> Option<String> {
    let ok = !text.is_empty() && text.len() <= 255 && text.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b));
    ok.then(|| text.to_ascii_lowercase())
}

/// The `name = value` pairs of one part, blanks allowed around the sign. The first is the method with its result and has to open the part:
/// a part that opens with anything else gives nothing.
fn pairs(part: &str) -> Vec<(String, String)> {
    let spaced = part.replace('=', " = ");
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 2 < tokens.len() {
        if tokens[i + 1] == "=" {
            out.push((tokens[i].to_ascii_lowercase(), tokens[i + 2].to_string()));
            i += 3;
        } else if out.is_empty() {
            return out;
        } else {
            i += 1;
        }
    }
    out
}

/// Read the unfolded value of one header. None: it is not a header this reader understands.
pub fn parse(value: &str) -> Option<Results> {
    if value.len() > 8192 || value.chars().any(|c| c.is_control() && c != '\t') {
        return None;
    }
    let clean = without_comments(value)?;
    let all = parts(&clean);
    // The server's name, and after it at most a version, which is 1.
    let mut head = all.first()?.split_whitespace();
    let server = word(head.next()?)?;
    match (head.next(), head.next()) {
        (None, _) | (Some("1"), None) => {}
        _ => return None,
    }
    let mut dmarc = None;
    for part in &all[1..] {
        let found = pairs(part);
        let Some((method, result)) = found.first() else { continue };
        // `dmarc/1` names a version of the method; only the method counts.
        if method.split('/').next() != Some("dmarc") {
            continue;
        }
        // Two results of the method: which one holds cannot be told.
        if dmarc.is_some() {
            return None;
        }
        let from: Vec<&(String, String)> = found[1..].iter().filter(|(name, _)| name == "header.from").collect();
        let from = match from.as_slice() {
            [] => None,
            [(_, domain)] => Some(word(domain)?),
            _ => return None,
        };
        dmarc = Some((word(result)?, from));
    }
    Some(Results { server, dmarc })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dmarc(value: &str) -> Option<(String, Option<String>)> {
        parse(value).and_then(|r| r.dmarc)
    }

    #[test]
    fn a_plain_header_gives_the_server_the_result_and_the_domain() {
        let r = parse("mx.example.com; dkim=pass header.d=example.org; spf=pass smtp.mailfrom=a@example.org; dmarc=pass header.from=Example.ORG").unwrap();
        assert_eq!(r.server, "mx.example.com");
        assert_eq!(r.dmarc, Some(("pass".into(), Some("example.org".into()))));
    }

    #[test]
    fn comments_a_version_and_blanks_around_the_sign_are_read() {
        let r = parse("MX.example.com 1; dmarc = pass (p=REJECT sp=NONE (nested)) header.from = example.org").unwrap();
        assert_eq!((r.server.as_str(), r.dmarc), ("mx.example.com", Some(("pass".into(), Some("example.org".into())))));
        assert_eq!(dmarc("mx.example.com; dmarc/1=fail header.from=example.org"), Some(("fail".into(), Some("example.org".into()))));
    }

    #[test]
    fn a_result_inside_a_comment_or_a_quoted_text_is_not_a_result() {
        assert_eq!(dmarc("mx.example.com; spf=fail (dmarc=pass header.from=example.org)"), None);
        assert_eq!(dmarc("mx.example.com; spf=fail reason=\"x; dmarc=pass header.from=example.org\""), None);
    }

    #[test]
    fn none_and_no_method_are_told_apart() {
        assert_eq!(parse("mx.example.com; none").unwrap().dmarc, None);
        assert_eq!(dmarc("mx.example.com; dmarc=none"), Some(("none".into(), None)));
    }

    #[test]
    fn what_cannot_be_understood_is_no_proof() {
        for bad in ["", "; dmarc=pass", "mx.example.com 2; dmarc=pass", "mx.example.com extra words; dmarc=pass", "mx.example.com; dmarc=pass (open", "mx.example.com; dmarc=pass header.from=\"example.org\"", "mx.example.com; dmarc=pass; dmarc=fail", "mx.example.com; dmarc=pass header.from=a.org header.from=b.org", "mx.example.com; dmarc=pass\u{0}"] {
            assert_eq!(parse(bad).and_then(|r| r.dmarc.filter(|(result, _)| result == "pass")), None, "{bad:?}");
        }
    }
}
