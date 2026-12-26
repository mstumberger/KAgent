//! The Hub's rate limit (docs/specs/datasets.md section 3, facts F36 to F38): a 429 carries the IETF `RateLimit` header,
//! `"<bucket>";r=<remaining>;t=<seconds until the window resets>` (bucket `api`, `pages` or `resolvers`). The words KAgent says
//! come from this parse, never from the body, and a header that does not look like that says "a few minutes".

use crate::web::Answer;

use super::HubError;

/// The bucket and the wait in seconds of a `RateLimit` header; `(None, None)` when it does not have the documented shape.
/// Spaces and the order of the parameters do not matter. With several buckets in one header the one that is used up (`r=0`)
/// wins, else the first. The bucket is untrusted text that goes into a sentence: it is kept only when it is a short plain word.
pub fn parse(header: &str) -> (Option<String>, Option<u64>) {
    let mut first = None;
    for entry in header.split(',') {
        let Some(found) = entry_of(entry) else { continue };
        if found.2 == Some(0) {
            return (Some(found.0), found.1);
        }
        first.get_or_insert(found);
    }
    first.map_or((None, None), |f| (Some(f.0), f.1))
}

/// `(bucket, t, r)` of one `"bucket";r=0;t=120` entry.
fn entry_of(entry: &str) -> Option<(String, Option<u64>, Option<u64>)> {
    let mut parts = entry.split(';').map(str::trim);
    let name = parts.next()?.strip_prefix('"')?.strip_suffix('"')?;
    if name.is_empty() || name.len() > 32 || !name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) {
        return None;
    }
    let (mut t, mut r) = (None, None);
    for p in parts {
        let Some((k, v)) = p.split_once('=') else { continue };
        let n = v.trim().parse::<u64>().ok();
        match k.trim() {
            "t" => t = n,
            "r" => r = n,
            _ => {}
        }
    }
    Some((name.to_string(), t, r))
}

/// The error of a 429 answer of the Hub or of the dataset viewer (not of GitHub, which has its own).
pub fn refusal(answer: &Answer) -> HubError {
    let (bucket, wait_s) = answer.header("ratelimit").map_or((None, None), parse);
    HubError::Limited { bucket, wait_s }
}

/// The sentence for the owner (datasets.md section 10).
pub fn words(bucket: Option<&str>, wait_s: Option<u64>) -> String {
    let what = bucket.map_or("the Hub's rate limit".to_string(), |b| format!("the Hub's rate limit for {b} requests"));
    match wait_s {
        Some(s) => format!("{what} is used up: try again in {s} s"),
        None => format!("{what} is used up: try again in a few minutes"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limit_header_gives_bucket_and_wait() {
        assert_eq!(parse("\"api\";r=0;t=120"), (Some("api".into()), Some(120)));
        assert_eq!(parse("\"resolvers\";r=0;t=5"), (Some("resolvers".into()), Some(5)));
        // Spaces and the order of the parameters do not matter.
        assert_eq!(parse("  \"pages\" ; t=7 ; r=0 "), (Some("pages".into()), Some(7)));
        // A bucket without a wait still names the bucket.
        assert_eq!(parse("\"api\";r=0"), (Some("api".into()), None));
        // Several buckets: the one that is used up.
        assert_eq!(parse("\"api\";r=40;t=10, \"resolvers\";r=0;t=99"), (Some("resolvers".into()), Some(99)));
        // A negative or non-numeric number is no wait.
        assert_eq!(parse("\"api\";t=-1;r=x"), (Some("api".into()), None));
        for garbage in ["", "garbage", "api;r=0;t=5", "\"\";t=5", "t=5", "\"a b\";t=5", "\"<img src=x>\";t=5", "\"api;t=5"] {
            assert_eq!(parse(garbage), (None, None), "{garbage}");
        }
    }

    #[test]
    fn the_words_say_the_bucket_and_the_wait() {
        assert_eq!(words(Some("api"), Some(120)), "the Hub's rate limit for api requests is used up: try again in 120 s");
        assert_eq!(words(None, None), "the Hub's rate limit is used up: try again in a few minutes");
        assert_eq!(words(Some("resolvers"), None), "the Hub's rate limit for resolvers requests is used up: try again in a few minutes");
    }
}
