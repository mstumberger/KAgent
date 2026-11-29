//! A tolerant XML tokenizer for feeds (markets.md section 4). It never fails: whatever it cannot read is text. Names are
//! lower-cased and keep their prefix (`dc:date`); entities and CDATA are decoded into `Text`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tok {
    Open { name: String, attrs: Vec<(String, String)>, selfclose: bool },
    Close(String),
    Text(String),
}

/// `&amp;` and its relatives, decimal and hex references; anything unknown stays as it was.
pub fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.char_indices().take(12).find(|(_, c)| *c == ';').map(|(i, _)| i);
        let decoded = end.and_then(|e| entity(&rest[1..e]).map(|c| (c, e)));
        match decoded {
            Some((c, e)) => {
                out.push_str(&c);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<String> {
    let simple = match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => " ",
        "ndash" => "-",
        "mdash" => "-",
        "hellip" => "...",
        "rsquo" | "lsquo" => "'",
        "ldquo" | "rdquo" => "\"",
        _ => "",
    };
    if !simple.is_empty() {
        return Some(simple.to_string());
    }
    let digits = name.strip_prefix('#')?;
    let code = match digits.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
        None => digits.parse::<u32>().ok()?,
    };
    char::from_u32(code).map(|c| c.to_string())
}

fn attrs_of(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = raw.trim();
    while !rest.is_empty() {
        let Some(eq) = rest.find('=') else { break };
        let name = rest[..eq].trim().to_ascii_lowercase();
        let after = rest[eq + 1..].trim_start();
        let Some(quote) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else {
            // An unquoted value runs to the next space.
            let end = after.find(char::is_whitespace).unwrap_or(after.len());
            out.push((name, decode_entities(&after[..end])));
            rest = after[end..].trim_start();
            continue;
        };
        let inner = &after[1..];
        let end = inner.find(quote).unwrap_or(inner.len());
        out.push((name, decode_entities(&inner[..end])));
        rest = inner.get(end + 1..).unwrap_or("").trim_start();
    }
    out
}

pub fn tokens(input: &str) -> Vec<Tok> {
    let input = input.trim_start_matches('\u{feff}');
    let mut out = Vec::new();
    let mut rest = input;
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            push_text(&mut out, rest);
            break;
        };
        if lt > 0 {
            push_text(&mut out, &rest[..lt]);
            rest = &rest[lt..];
        }
        if let Some(body) = rest.strip_prefix("<![CDATA[") {
            let end = body.find("]]>").unwrap_or(body.len());
            if end > 0 {
                out.push(Tok::Text(body[..end].to_string()));
            }
            rest = body.get(end + 3..).unwrap_or("");
        } else if let Some(body) = rest.strip_prefix("<!--") {
            rest = body.find("-->").map(|e| &body[e + 3..]).unwrap_or("");
        } else if rest.starts_with("<?") || rest.starts_with("<!") {
            rest = rest.find('>').map(|e| &rest[e + 1..]).unwrap_or("");
        } else if let Some(gt) = rest.find('>') {
            let inner = &rest[1..gt];
            rest = &rest[gt + 1..];
            if let Some(name) = inner.strip_prefix('/') {
                out.push(Tok::Close(name.trim().to_ascii_lowercase()));
            } else if inner.is_empty() || inner.starts_with(|c: char| c.is_whitespace()) {
                push_text(&mut out, &format!("<{inner}>"));
            } else {
                let selfclose = inner.ends_with('/');
                let inner = inner.trim_end_matches('/');
                let (name, attrs) = match inner.find(char::is_whitespace) {
                    Some(sp) => (&inner[..sp], attrs_of(&inner[sp..])),
                    None => (inner, Vec::new()),
                };
                out.push(Tok::Open { name: name.to_ascii_lowercase(), attrs, selfclose });
            }
        } else {
            // A `<` that never closes: the rest is text.
            push_text(&mut out, rest);
            break;
        }
    }
    out
}

fn push_text(out: &mut Vec<Tok>, raw: &str) {
    let text = decode_entities(raw);
    if !text.trim().is_empty() {
        out.push(Tok::Text(text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entities_and_cdata_are_decoded_and_unknown_ones_stay() {
        assert_eq!(decode_entities("A &amp; B &lt;b&gt; &#65;&#x42; &bogus; &"), "A & B <b> AB &bogus; &");
        let t = tokens("<a x='1&amp;2'><![CDATA[<b>raw</b> & more]]></a>");
        assert_eq!(t[0], Tok::Open { name: "a".into(), attrs: vec![("x".into(), "1&2".into())], selfclose: false });
        assert_eq!(t[1], Tok::Text("<b>raw</b> & more".into()));
        assert_eq!(t[2], Tok::Close("a".into()));
    }

    #[test]
    fn odd_input_never_fails() {
        for input in ["", "<", "<a", "plain text", "<a><b></a>", "<!-- never closed", "<?xml", "\u{feff}<a/>", "<a b=c d>x</a>", "< not a tag >"] {
            let _ = tokens(input);
        }
        assert_eq!(tokens("\u{feff}<a/>"), vec![Tok::Open { name: "a".into(), attrs: vec![], selfclose: true }]);
        assert_eq!(tokens("<a href=x d>"), vec![Tok::Open { name: "a".into(), attrs: vec![("href".into(), "x".into())], selfclose: false }]);
    }
}
