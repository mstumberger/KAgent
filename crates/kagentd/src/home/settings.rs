//! `settings.home` (home-assistant.md section 2). The whole section is a protected key of the `settings` tool: the agent can neither point
//! KAgent at another server, switch it on, nor raise the cap. The token is not here (section 3).

use reqwest::Url;
use serde::{Deserialize, Serialize};

use crate::sections::SectionError;
use crate::settings::Settings;

pub const KEY: &str = "home";
/// The most entity ids `sensitive` and `unattended` each hold.
pub const LIST_MAX: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct HomeSection {
    pub enabled: bool,
    /// The origin of the server: `http(s)://host[:port]`.
    pub url: String,
    /// At most this many entities in one action (1 to 100).
    pub max_entities: u32,
    /// Entities the owner marks sensitive (a switch that drives a garage relay): treated like a lock (section 6.4).
    pub sensitive: Vec<String>,
    /// Entities an ordinary action may change from a place nobody watches (a task, a workflow, a subagent; section 6.5). Default none.
    pub unattended: Vec<String>,
    /// At most this many `act` calls between two messages of the owner in one conversation (1 to 100; section 6.6).
    pub max_acts_per_turn: u32,
}

impl Default for HomeSection {
    fn default() -> Self {
        Self { enabled: false, url: String::new(), max_entities: 20, sensitive: Vec::new(), unattended: Vec::new(), max_acts_per_turn: 10 }
    }
}

impl HomeSection {
    pub fn validate(&self) -> Result<(), SectionError> {
        let bad = |message: String| SectionError::Invalid { key: KEY.into(), message };
        if !(1..=100).contains(&self.max_entities) {
            return Err(bad(format!("maxEntities must be between 1 and 100, not {}", self.max_entities)));
        }
        if !(1..=100).contains(&self.max_acts_per_turn) {
            return Err(bad(format!("maxActsPerTurn must be between 1 and 100, not {}", self.max_acts_per_turn)));
        }
        for (key, list) in [("sensitive", &self.sensitive), ("unattended", &self.unattended)] {
            if list.len() > LIST_MAX {
                return Err(bad(format!("{key} holds at most {LIST_MAX} entity ids")));
            }
            if let Some(id) = list.iter().find(|id| !super::client::entity_ok(id)) {
                return Err(bad(format!("{key}: '{}' is not an entity id (domain.object_id, lowercase)", crate::net::guard::clean::line(id, 80))));
            }
        }
        // A sensitive domain never runs unattended; a cover may be listed (blinds at sunset), and is still refused while its class is not
        // a harmless one (the class is read at the call).
        if let Some(id) = self.unattended.iter().find(|id| self.sensitive.contains(id) || super::table::sensitive(id, Some(super::table::HARMLESS_COVERS[0]))) {
            return Err(bad(format!("unattended: {id} asks every time, so it never runs unattended")));
        }
        if !self.url.is_empty() {
            check_url(&self.url).map_err(|e| bad(format!("url: {e}")))?;
        }
        if self.enabled && self.url.is_empty() {
            return Err(bad("set the address before switching it on".into()));
        }
        Ok(())
    }

    /// The origin to talk to, when the section is complete.
    pub fn origin(&self) -> Option<Url> {
        check_url(&self.url).ok()
    }
}

impl Settings {
    pub fn home_config(&self) -> HomeSection {
        self.section::<HomeSection>(KEY).unwrap_or_default()
    }
}

/// The address of the server (section 2): the origin only, `https`, or `http` for a host of this machine or the home network. The
/// classification of a host is the web guard's (`web::guard::check_host`): what it refuses as local is what may be plain http here.
pub fn check_url(raw: &str) -> Result<Url, String> {
    use crate::web::guard::{check_shape, host_of, Refusal};
    let url = check_shape(raw).map_err(|r| match r {
        Refusal::UserInfo => "the address has a user:password@ part: the token is set apart, never in the address".to_string(),
        Refusal::NoHost => "the address has no host".to_string(),
        _ => "the address is http:// or https:// with a host, like http://homeassistant.local:8123".to_string(),
    })?;
    if url.fragment().is_some() || url.query().is_some() {
        return Err("the address is the server alone: take out the ? or # part".into());
    }
    if !(url.path().is_empty() || url.path() == "/") {
        return Err("the address is the server alone (like http://homeassistant.local:8123), without a path".into());
    }
    let host = host_of(&url).ok_or("the address has no host")?;
    if url.scheme() == "http" && crate::web::guard::check_host(&host).is_ok() {
        return Err(format!("{host} is not on this machine or the home network: use https://, or the token would cross the internet in clear text"));
    }
    Ok(url)
}

/// The remembered rules without a `home` rule whose key does not end with `;` (section 6.1): such a key would cover every device whose id
/// starts with it (`light.a` would cover `light.ab`), or every device at all. Applied wherever the rules are loaded or replaced.
pub fn sound_rules(rules: Vec<kagent_core::permission::AllowRule>) -> Vec<kagent_core::permission::AllowRule> {
    rules.into_iter().filter(|r| r.tool != super::tool::NAME || r.prefix.ends_with(';')).collect()
}

/// The origin of an address (`http://host:port`), empty when it is not one.
pub fn origin_of(url: &str) -> String {
    check_url(url).map(|u| u.origin().ascii_serialization()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_is_one_origin_and_plain_http_only_at_home() {
        for ok in ["http://homeassistant.local:8123", "http://192.168.1.20:8123/", "http://10.0.0.5", "http://127.0.0.1:8123", "http://[::1]:8123", "http://ha.internal:8123", "https://ha.example.org", "https://ha.example.org:8443/", "https://192.168.1.20:8123"] {
            assert!(check_url(ok).is_ok(), "{ok}: {:?}", check_url(ok));
        }
        for (bad, why) in [
            ("http://ha.example.org:8123", "use https://"),
            ("http://8.8.8.8:8123", "use https://"),
            ("ftp://homeassistant.local", "http:// or https://"),
            ("homeassistant.local:8123", "http:// or https://"),
            ("https://user:pw@ha.example.org", "user:password@"),
            ("https://ha.example.org/api", "without a path"),
            ("https://ha.example.org/?token=x", "? or #"),
            ("https://ha.example.org/#x", "? or #"),
        ] {
            let e = check_url(bad).unwrap_err();
            assert!(e.contains(why), "{bad}: {e}");
        }
        assert_eq!(origin_of("http://homeassistant.local:8123/"), "http://homeassistant.local:8123");
        assert_eq!(origin_of("not an address"), "");
    }

    #[test]
    fn off_by_default_with_a_cap_and_typos_fail_loudly() {
        let mut s = Settings::defaults();
        assert_eq!(s.home_config(), HomeSection { enabled: false, url: String::new(), max_entities: 20, sensitive: vec![], unattended: vec![], max_acts_per_turn: 10 });
        let err = s.patch(serde_json::json!({"home": {"enabled": true}})).unwrap_err().to_string();
        assert!(err.contains("set the address before switching it on"), "{err}");
        s.patch(serde_json::json!({"home": {"url": "http://homeassistant.local:8123", "enabled": true}})).unwrap();
        assert!(s.home_config().enabled);
        for bad in [0, 101] {
            assert!(s.patch(serde_json::json!({"home": {"maxEntities": bad}})).unwrap_err().to_string().contains("maxEntities must be between 1 and 100"));
        }
        assert!(s.patch(serde_json::json!({"home": {"url": "http://ha.example.org"}})).unwrap_err().to_string().contains("use https://"));
        assert!(s.patch(serde_json::json!({"home": {"maxEntitis": 5}})).unwrap_err().to_string().contains("did you mean \"maxEntities\"?"));
        assert!(s.patch(serde_json::json!({"home": {"token": "abc"}})).is_err(), "no field can hold the token");
        assert_eq!(s.home_config().url, "http://homeassistant.local:8123", "a refused patch changes nothing");
    }
}
