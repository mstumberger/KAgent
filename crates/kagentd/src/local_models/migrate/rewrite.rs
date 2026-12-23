//! The write half of references (local-models.md section 13D.3 steps 6 and 7, 13D.4): a value at a settings path read and set, the
//! patch of the top-level keys that changed, and one `model:` line of a profile or workflow rewritten atomically with its mode kept,
//! only when it still holds the value it is expected to hold.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use serde_json::{Map, Value};

use super::refs::model_line;

/// Set the string at a settings path to `new`, only when it is `old` now. Answers whether it was set.
pub fn set_if(v: &mut Value, path: &[Value], old: &str, new: &str) -> bool {
    let mut at = v;
    for seg in path {
        let next = match seg {
            Value::String(k) => at.get_mut(k.as_str()),
            Value::Number(n) => n.as_u64().and_then(|i| usize::try_from(i).ok()).and_then(|i| at.get_mut(i)),
            _ => None,
        };
        match next {
            Some(n) => at = n,
            None => return false,
        }
    }
    if at.as_str() == Some(old) {
        *at = Value::String(new.to_string());
        true
    } else {
        false
    }
}

/// A patch of `PUT /api/settings` that holds the whole value of each top-level key that differs between `before` and `after`.
pub fn patch_of(before: &Value, after: &Value) -> Value {
    let mut out = Map::new();
    if let (Some(b), Some(a)) = (before.as_object(), after.as_object()) {
        for (k, v) in a {
            if b.get(k) != Some(v) {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    Value::Object(out)
}

/// The part of `patch` that may still be written: a top-level key goes only when its value in `now` is the value in `before` (what the
/// plan read), so a change the owner made meanwhile is never overwritten. Answers the patch and the keys that were left.
pub fn keep_unchanged(before: &Value, now: &Value, patch: Value) -> (Value, Vec<String>) {
    let mut out = Map::new();
    let mut left = Vec::new();
    for (k, v) in patch.as_object().into_iter().flatten() {
        if before.get(k) == now.get(k) {
            out.insert(k.clone(), v.clone());
        } else {
            left.push(k.clone());
        }
    }
    (Value::Object(out), left)
}

/// The top-level key of a settings path as `refs::path_text` writes it (`routing.routes.x.entries[0].model` is `routing`).
pub fn top_key(at: &str) -> &str {
    at.split(['.', '[']).next().unwrap_or(at)
}

/// Rewrite line `line` (1-based) of `file` from `model: <old>` to `model: <new>` (its indent and quotes kept). Refused when the line is
/// not that line any more. The file is written atomically with its mode kept; a link is never written through.
pub fn file_line(file: &Path, line: usize, old: &str, new: &str) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(file).map_err(|e| format!("{} cannot be read ({e})", file.display()))?;
    if !meta.file_type().is_file() {
        return Err(format!("{} is not a regular file", file.display()));
    }
    let text = std::fs::read_to_string(file).map_err(|e| format!("{} cannot be read ({e})", file.display()))?;
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let Some(at) = line.checked_sub(1).and_then(|i| lines.get_mut(i)) else { return Err(format!("{} has no line {line} any more", file.display())) };
    let (body, cr) = match at.strip_suffix('\r') {
        Some(b) => (b.to_string(), "\r"),
        None => (at.clone(), ""),
    };
    let Some((indent, value, quote)) = model_line(&body) else { return Err(format!("line {line} of {} is not a model line any more", file.display())) };
    if value != old {
        return Err(format!("line {line} of {} names {value} now, not {old}: left as it is", file.display()));
    }
    *at = format!("{indent}model: {quote}{new}{quote}{cr}");
    let mode = meta.permissions().mode() & 0o7777;
    kagent_core::atomic::write_with(file, lines.join("\n").as_bytes(), kagent_core::atomic::Options { mode: Some(mode), sync: true }).map_err(|e| format!("{} could not be written ({e})", file.display()))
}

/// Whether a string names `<provider>::` (any string of the settings, any line of a file): the provider then stays on. The id must
/// stand alone (`myollama::x` does not name `ollama`).
pub fn names_provider(text: &str, provider: &str) -> bool {
    let needle = format!("{provider}::");
    text.match_indices(&needle).any(|(i, _)| text[..i].chars().next_back().is_none_or(|c| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The value at a settings path (keys and indexes).
    fn get<'a>(v: &'a Value, path: &[Value]) -> Option<&'a Value> {
        path.iter().try_fold(v, |at, seg| match seg {
            Value::String(k) => at.get(k.as_str()),
            Value::Number(n) => at.get(usize::try_from(n.as_u64()?).ok()?),
            _ => None,
        })
    }

    #[test]
    fn a_path_is_read_and_set_only_when_it_holds_the_old_value() {
        let mut v = json!({"chatModel": "ollama::a", "routing": {"routes": {"main.x": {"entries": [{"model": "g::b"}, {"model": "ollama::a"}]}}}});
        let path = vec![json!("routing"), json!("routes"), json!("main.x"), json!("entries"), json!(1), json!("model")];
        assert_eq!(get(&v, &path), Some(&json!("ollama::a")), "a route name with a dot is one key");
        assert!(!set_if(&mut v, &path, "ollama::other", "local::a"), "not what it holds");
        let before = v.clone();
        assert!(set_if(&mut v, &path, "ollama::a", "local::a"));
        assert_eq!(get(&v, &path), Some(&json!("local::a")));
        assert!(!set_if(&mut v, &[json!("nope"), json!(3)], "x", "y"));
        assert_eq!(patch_of(&before, &v), json!({"routing": v["routing"]}), "only the key that changed, whole");
    }

    #[test]
    fn a_key_the_owner_changed_meanwhile_is_not_written() {
        let before = json!({"chatModel": "ollama::a", "visionModel": "ollama::v", "routing": {"routes": {}}});
        let mut after = before.clone();
        after["chatModel"] = json!("local::a");
        after["visionModel"] = json!("local::v");
        let patch = patch_of(&before, &after);
        let mut now = before.clone();
        now["chatModel"] = json!("openai::mine");
        let (kept, left) = keep_unchanged(&before, &now, patch);
        assert_eq!(kept, json!({"visionModel": "local::v"}));
        assert_eq!(left, vec!["chatModel".to_string()]);
        assert_eq!((top_key("routing.routes.x.entries[0].model"), top_key("agents[1]"), top_key("chatModel")), ("routing", "agents", "chatModel"));
    }

    #[test]
    fn a_model_line_is_rewritten_with_its_indent_quotes_and_mode_and_only_when_it_still_holds_the_ref() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("w.yaml");
        std::fs::write(&f, "members:\n  - name: a\n    model: \"ollama::q\"\r\n  - model: ollama::q\n").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o640)).unwrap();
        file_line(&f, 3, "ollama::q", "local::q").unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "members:\n  - name: a\n    model: \"local::q\"\r\n  - model: ollama::q\n");
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o640);
        assert!(file_line(&f, 3, "ollama::q", "local::q").unwrap_err().contains("names local::q now"));
        assert!(file_line(&f, 4, "ollama::q", "local::q").unwrap_err().contains("not a model line"));
        assert!(file_line(&f, 40, "ollama::q", "local::q").unwrap_err().contains("no line 40"));
        let link = d.path().join("l.yaml");
        std::os::unix::fs::symlink(&f, &link).unwrap();
        assert!(file_line(&link, 3, "local::q", "x::y").unwrap_err().contains("not a regular file"));
    }

    #[test]
    fn a_provider_is_named_only_by_its_own_id() {
        assert!(names_provider("ollama::q", "ollama"));
        assert!(names_provider("model: \"ollama::q\"", "ollama"));
        assert!(!names_provider("myollama::q", "ollama"));
        assert!(!names_provider("ollama-2::q", "ollama"));
        assert!(names_provider("ollama-2::q", "ollama-2"));
        assert!(!names_provider("ollama", "ollama"));
    }
}
