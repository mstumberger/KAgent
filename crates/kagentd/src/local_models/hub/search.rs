//! Search of the Hub (local-models.md section 10): the request, the hits, and what a licence means for a warning.
//! Pure; the answers are the Hub's, parsed tolerantly (an item without an id is skipped).

use serde::Serialize;
use serde_json::Value;

use super::client::urlencode;
use super::repo::Gated;

pub const PAGE: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Downloads,
    Recent,
}

impl Sort {
    pub fn parse(s: Option<&str>) -> Self {
        match s {
            Some("recent") => Self::Recent,
            _ => Self::Downloads,
        }
    }

    fn param(self) -> &'static str {
        match self {
            Self::Downloads => "downloads",
            Self::Recent => "lastModified",
        }
    }
}

/// `/api/models?...` for a search by name or author, GGUF repositories only, `cursor` from the last page.
pub fn search_path(query: &str, sort: Sort, cursor: Option<&str>) -> String {
    let mut p = format!("/api/models?search={}&filter=gguf&sort={}&direction=-1&limit={PAGE}", urlencode(query.trim()), sort.param());
    if let Some(c) = cursor.filter(|c| !c.is_empty()) {
        p.push_str(&format!("&cursor={}", urlencode(c)));
    }
    p
}

/// The `cursor` of the Hub's `next` link.
pub fn cursor_of(next_link: &str) -> Option<String> {
    let url = reqwest::Url::parse(next_link).ok()?;
    url.query_pairs().find(|(k, _)| k == "cursor").map(|(_, v)| v.into_owned())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub id: String,
    pub author: String,
    pub downloads: u64,
    pub likes: u64,
    pub created_at: Option<String>,
    pub license: Option<String>,
}

pub fn parse_hits(v: &Value) -> Vec<Hit> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter(|x| x.get("private").and_then(Value::as_bool) != Some(true))
        .filter_map(|x| {
            let id = x.get("id").or_else(|| x.get("modelId")).and_then(Value::as_str).filter(|i| super::repo::valid_repo_id(i))?.to_string();
            let license = x.get("tags").and_then(Value::as_array).and_then(|t| t.iter().filter_map(Value::as_str).find_map(|t| t.strip_prefix("license:"))).map(str::to_string);
            Some(Hit {
                author: id.split('/').next().unwrap_or("").to_string(),
                downloads: x.get("downloads").and_then(Value::as_u64).unwrap_or(0),
                likes: x.get("likes").and_then(Value::as_u64).unwrap_or(0),
                created_at: x.get("createdAt").and_then(Value::as_str).map(str::to_string),
                license,
                id,
            })
        })
        .collect()
}

/// Whether a licence id says no commercial use (`cc-by-nc-4.0`, `*-noncommercial`, `non-commercial`).
pub fn non_commercial(license: &str) -> bool {
    let l = license.to_ascii_lowercase();
    l.split(['-', '_', '.', ' ']).any(|w| w == "nc" || w == "noncommercial") || l.contains("non-commercial") || l.contains("noncommercial")
}

/// The warnings the dialog shows for a licence and a gated flag (local-models.md section 10).
pub fn license_warnings(license: Option<&str>, gated: Gated) -> Vec<String> {
    let mut out = Vec::new();
    match license.map(str::trim).filter(|l| !l.is_empty()) {
        None => out.push("Licence not stated: read the card before you use this model for anything but trying it.".to_string()),
        Some(l) if matches!(l.to_ascii_lowercase().as_str(), "other" | "unknown") => out.push("Licence is \"other\": it is described in the repository's files; read it before you use this model for work.".to_string()),
        Some(l) if non_commercial(l) => out.push(format!("Non-commercial licence ({l}): not for commercial use.")),
        Some(_) => {}
    }
    if gated != Gated::No {
        out.push("Gated: the Hub asks you to accept the licence and to use a token to download it.".to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECORDED: &str = include_str!("fixtures/search.json");

    #[test]
    fn the_recorded_search_parses_into_hits() {
        let v: Value = serde_json::from_str(RECORDED).unwrap();
        let hits = parse_hits(&v["items"]);
        assert_eq!(hits.len(), 5);
        assert_eq!((hits[0].id.as_str(), hits[0].author.as_str(), hits[0].downloads, hits[0].likes, hits[0].license.as_deref()), ("unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF", "unsloth", 467425, 1248, Some("apache-2.0")));
        assert!(hits.windows(2).all(|w| w[0].downloads >= w[1].downloads), "sorted by downloads as asked");
        assert!(hits[0].created_at.as_deref().unwrap().starts_with("2025-07-31"));
    }

    #[test]
    fn a_hit_without_an_id_or_a_private_one_is_skipped() {
        let v = serde_json::json!([{"downloads": 1}, {"id": "a/b", "private": true}, {"id": "../x"}, {"id": "ok/repo", "downloads": 5}]);
        let hits = parse_hits(&v);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "ok/repo");
        assert!(parse_hits(&serde_json::json!({"error": "x"})).is_empty());
    }

    #[test]
    fn the_request_names_gguf_the_sort_and_the_page() {
        assert_eq!(search_path("qwen3 coder", Sort::Downloads, None), "/api/models?search=qwen3%20coder&filter=gguf&sort=downloads&direction=-1&limit=20");
        assert_eq!(search_path("a&b=c", Sort::Recent, Some("eyJ4Ijox")), "/api/models?search=a%26b%3Dc&filter=gguf&sort=lastModified&direction=-1&limit=20&cursor=eyJ4Ijox");
        assert_eq!(Sort::parse(Some("recent")), Sort::Recent);
        assert_eq!(Sort::parse(Some("anything")), Sort::Downloads);
        assert_eq!(cursor_of("https://huggingface.co/api/models?search=x&cursor=abc%3D&limit=20").as_deref(), Some("abc="));
        assert_eq!(cursor_of("https://huggingface.co/api/models"), None);
    }

    #[test]
    fn licences_that_warn() {
        assert!(non_commercial("cc-by-nc-4.0") && non_commercial("cc-by-nc-sa-4.0") && non_commercial("other-noncommercial") && non_commercial("CC-BY-NC-ND-4.0"));
        assert!(!non_commercial("apache-2.0") && !non_commercial("mit") && !non_commercial("llama3.1") && !non_commercial("gemma") && !non_commercial("agpl-3.0") && !non_commercial("cc-by-4.0"));
        assert!(license_warnings(Some("apache-2.0"), Gated::No).is_empty());
        assert!(license_warnings(Some("mit"), Gated::No).is_empty());
        assert!(license_warnings(None, Gated::No)[0].contains("not stated"));
        assert!(license_warnings(Some("other"), Gated::No)[0].contains("\"other\""));
        assert!(license_warnings(Some("cc-by-nc-4.0"), Gated::No)[0].contains("Non-commercial"));
        let both = license_warnings(Some("cc-by-nc-4.0"), Gated::Manual);
        assert_eq!(both.len(), 2);
        assert!(both[1].contains("Gated") && both[1].contains("token"));
    }
}
