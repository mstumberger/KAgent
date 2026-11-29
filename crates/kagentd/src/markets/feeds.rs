//! The starter list of feeds (markets.md section 4): a data file, each with its name, address, kind and a note of its terms.

use serde::Deserialize;

use super::settings::MarketsSection;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeedDef {
    pub id: String,
    pub name: String,
    pub url: String,
    pub kind: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct File {
    #[allow(dead_code)]
    schema_version: u32,
    #[allow(dead_code)]
    checked: String,
    feeds: Vec<FeedDef>,
}

const DATA: &str = include_str!("data/feeds.json");

pub fn starter() -> Vec<FeedDef> {
    serde_json::from_str::<File>(DATA).map(|f| f.feeds).unwrap_or_default()
}

/// The feeds to read now: the starter list without those switched off, then the owner's own.
pub fn active(cfg: &MarketsSection) -> Vec<FeedDef> {
    let mut out: Vec<FeedDef> = starter().into_iter().filter(|f| !cfg.feeds.disabled.contains(&f.id)).collect();
    out.extend(cfg.feeds.custom.iter().map(|c| FeedDef { id: c.id.clone(), name: c.name.clone(), url: c.url.clone(), kind: c.kind.clone(), note: "your own feed".into() }));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_list_parses_and_every_feed_is_a_plain_https_address_with_a_terms_note() {
        let list = starter();
        assert_eq!(list.len(), 9);
        let mut ids: Vec<&str> = list.iter().map(|f| f.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), list.len(), "ids are unique");
        for f in &list {
            assert!(f.url.starts_with("https://") && !f.note.is_empty() && !f.name.is_empty(), "{f:?}");
            assert!(matches!(f.kind.as_str(), "news" | "central_bank" | "regulator" | "crypto"), "{f:?}");
            assert!(crate::web::check_feed_url(&f.url).is_ok(), "{}", f.url);
        }
        assert!(!list.iter().any(|f| f.url.contains("coindesk")), "a feed that was not confirmed is left out");
    }

    #[test]
    fn switched_off_feeds_are_not_active() {
        let mut cfg = MarketsSection::default();
        assert_eq!(active(&cfg).len(), 9);
        cfg.feeds.disabled = vec!["decrypt".into()];
        assert!(!active(&cfg).iter().any(|f| f.id == "decrypt"));
    }
}
