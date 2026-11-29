//! The watchlist, `<config>/markets.json` (markets.md section 3): the owner's assets, and the shipped table of usual names that matching adds.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::types::Asset;

pub const MAX_ASSETS: usize = 200;
const ALIASES: &str = include_str!("data/aliases.json");

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Watchlist {
    pub schema_version: u32,
    pub assets: Vec<Asset>,
}

impl Default for Watchlist {
    fn default() -> Self {
        Self { schema_version: 1, assets: Vec::new() }
    }
}

pub fn path(config_dir: &Path) -> PathBuf {
    config_dir.join("markets.json")
}

/// The file, or an empty list when there is none or it cannot be read.
pub fn load(config_dir: &Path) -> Watchlist {
    std::fs::read(path(config_dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn ticker_ok(t: &str) -> bool {
    !t.is_empty() && t.len() <= 12 && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

/// A list as the owner may save it: tickers upper-cased, unique, at most 200 assets, short names and aliases.
pub fn clean(mut list: Watchlist) -> Result<Watchlist, String> {
    if list.assets.len() > MAX_ASSETS {
        return Err(format!("at most {MAX_ASSETS} assets"));
    }
    let mut seen = std::collections::HashSet::new();
    for a in &mut list.assets {
        a.ticker = a.ticker.trim().to_uppercase();
        a.name = a.name.trim().chars().take(60).collect();
        a.aliases = a.aliases.iter().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).take(10).map(|x| x.chars().take(40).collect()).collect();
        if !ticker_ok(&a.ticker) {
            return Err(format!("\"{}\" is not a ticker (1 to 12 letters, digits, . or -)", a.ticker));
        }
        if !seen.insert(a.ticker.clone()) {
            return Err(format!("{} is on the list twice", a.ticker));
        }
    }
    list.schema_version = 1;
    Ok(list)
}

pub fn save(config_dir: &Path, list: Watchlist) -> Result<Watchlist, String> {
    let list = clean(list)?;
    let tmp = path(config_dir).with_extension("tmp");
    let body = serde_json::to_vec_pretty(&list).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(config_dir).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, body).and_then(|_| std::fs::rename(&tmp, path(config_dir))).map_err(|e| format!("the list could not be saved: {e}"))?;
    Ok(list)
}

/// The shipped names of common tickers (upper-case ticker to lower-case names).
pub fn shipped_aliases() -> HashMap<String, Vec<String>> {
    #[derive(Deserialize)]
    struct File {
        aliases: HashMap<String, Vec<String>>,
    }
    serde_json::from_str::<File>(ALIASES).map(|f| f.aliases).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markets::types::AssetClass;

    fn asset(t: &str) -> Asset {
        Asset { ticker: t.into(), name: String::new(), aliases: vec![], class: AssetClass::Crypto }
    }

    #[test]
    fn a_list_is_cleaned_saved_and_read_back_and_a_bad_one_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(dir.path()).assets.is_empty());
        let saved = save(dir.path(), Watchlist { assets: vec![asset(" btc "), Asset { aliases: vec![" ether ".into(), "".into()], ..asset("eth") }], ..Watchlist::default() }).unwrap();
        assert_eq!(saved.assets[0].ticker, "BTC");
        assert_eq!(load(dir.path()), saved);
        assert_eq!(load(dir.path()).assets[1].aliases, vec!["ether"]);
        for bad in [vec![asset("")], vec![asset("a b")], vec![asset("BTC"), asset("btc")], vec![asset("WAYTOOLONGTICKER")]] {
            assert!(clean(Watchlist { assets: bad, ..Watchlist::default() }).is_err());
        }
        assert!(clean(Watchlist { assets: (0..201).map(|n| asset(&format!("T{n}"))).collect(), ..Watchlist::default() }).is_err());
        std::fs::write(path(dir.path()), b"{\"assets\": [], \"bogus\": 1}").unwrap();
        assert!(load(dir.path()).assets.is_empty(), "an unreadable file is an empty list, never a crash");
    }

    #[test]
    fn the_shipped_table_parses() {
        let t = shipped_aliases();
        assert!(t["BTC"].contains(&"bitcoin".to_string()) && t["NVDA"].contains(&"nvidia".to_string()) && t.len() > 30);
    }
}
