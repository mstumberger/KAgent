//! `settings.netguard` (docs/specs/network-guard.md section 9, config.md section 28). The whole section is a protected key of the
//! `settings` tool: the agent cannot switch blocking on or raise a cap. Keys arrive with the stage that reads them; N1 has `blocking`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::clean;
use crate::sections::SectionError;
use crate::settings::Settings;

/// Hard caps in code: no setting goes past them.
pub const HARD_MAX_DAYS: u32 = 30;
pub const HARD_MAX_ENTRIES: u32 = 1000;
pub const HARD_PER_MINUTE: u32 = 20;
pub const HARD_PER_HOUR: u32 = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct BlockingConfig {
    /// The kill switch (S-07): off refuses every block, quarantine and lockdown before any request.
    pub enabled: bool,
    pub default_minutes: u32,
    pub max_days: u32,
    pub max_entries: u32,
    pub per_minute: u32,
    pub per_hour: u32,
}

impl Default for BlockingConfig {
    fn default() -> Self {
        Self { enabled: false, default_minutes: 60, max_days: 7, max_entries: 200, per_minute: 5, per_hour: 30 }
    }
}

/// The rule ids of network-guard.md section 10: what `detection.disabled` may name.
pub const RULE_IDS: [&str; 5] = ["guard-mining-port", "guard-pool-dns", "guard-upload-new-dest", "guard-block-leak", "guard-containment-missing"];
/// The curated mining-pool names (section 10); a name with a label `stratum` matches too, always.
pub const DEFAULT_POOLS: [&str; 10] = ["nicehash.com", "minergate.com", "nanopool.org", "supportxmr.com", "moneroocean.stream", "hashvault.pro", "f2pool.com", "antpool.com", "slushpool.com", "xmrpool.eu"];
pub const MAX_PORTS: usize = 64;
pub const MAX_POOLS: usize = 500;

/// `netguard.detection` (section 9). Ports are numbers so that 70000 is refused with a reason on load, not by the parser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct DetectionConfig {
    pub mining_ports: Vec<u32>,
    pub pool_domains: Vec<String>,
    /// Spelled `uploadMiB` in the file (config.md), which `rename_all` would make `uploadMib`.
    #[serde(rename = "uploadMiB")]
    pub upload_mib: u32,
    pub disabled: Vec<String>,
}

impl Default for DetectionConfig {
    fn default() -> Self {
        Self { mining_ports: vec![3333, 4444, 14433, 14444, 45560], pool_domains: DEFAULT_POOLS.iter().map(|s| s.to_string()).collect(), upload_mib: 100, disabled: vec![] }
    }
}

/// A pool name: letters, digits, `-` and `.`, labels not empty, at most 253 characters.
pub fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 253 && n.split('.').all(|l| !l.is_empty() && l.len() <= 63 && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
}

impl DetectionConfig {
    fn check(&self) -> Result<(), String> {
        if self.mining_ports.len() > MAX_PORTS || self.mining_ports.iter().any(|p| !(1..=65535).contains(p)) {
            return Err(format!("detection.miningPorts is at most {MAX_PORTS} ports, each 1 to 65535"));
        }
        if self.pool_domains.len() > MAX_POOLS || self.pool_domains.iter().any(|n| !valid_name(n)) {
            return Err(format!("detection.poolDomains is at most {MAX_POOLS} names of letters, digits, '-' and '.'"));
        }
        if !(10..=100_000).contains(&self.upload_mib) {
            return Err("detection.uploadMiB is 10 to 100000".into());
        }
        if let Some(bad) = self.disabled.iter().find(|r| !RULE_IDS.contains(&r.as_str())) {
            return Err(format!("detection.disabled names rules of network-guard.md section 10, not '{}'", clean::line(bad, 40)));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct RetentionDays {
    pub names: u32,
}

impl Default for RetentionDays {
    fn default() -> Self {
        Self { names: 7 }
    }
}

/// `netguard.dns` (section 23): the owner's switch for DNS sessions of the router's sniffer, how long the questions are kept, and the
/// longest session (1 to 10 minutes: the owner decided on short sessions, plans/network-guard.md D5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct DnsConfig {
    pub enabled: bool,
    pub retention_hours: u32,
    pub session_minutes: u32,
}

impl Default for DnsConfig {
    fn default() -> Self {
        Self { enabled: false, retention_hours: 24, session_minutes: 10 }
    }
}

/// Which network alerts are said in an open live voice session (section 13.3, S-23).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Spoken {
    Off,
    #[default]
    High,
    Review,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct NetguardSection {
    pub blocking: BlockingConfig,
    /// The detection rules on or off (section 9).
    pub enabled: bool,
    pub detection: DetectionConfig,
    pub retention_days: RetentionDays,
    /// Which network alerts are said (N5).
    pub spoken: Spoken,
    /// At most this many network alerts said in 10 minutes (N5).
    pub spoken_per10_min: u32,
    /// DNS per device (N9).
    pub dns: DnsConfig,
}

impl Default for NetguardSection {
    fn default() -> Self {
        Self { blocking: BlockingConfig::default(), enabled: true, detection: DetectionConfig::default(), retention_days: RetentionDays::default(), spoken: Spoken::High, spoken_per10_min: 3, dns: DnsConfig::default() }
    }
}

impl NetguardSection {
    pub fn validate(&self) -> Result<(), SectionError> {
        let invalid = |message| SectionError::Invalid { key: "netguard".into(), message };
        self.blocking.check().map_err(invalid)?;
        self.detection.check().map_err(invalid)?;
        if !(1..=30).contains(&self.retention_days.names) {
            return Err(invalid("retentionDays.names is 1 to 30".into()));
        }
        if !(1..=10).contains(&self.spoken_per10_min) {
            return Err(invalid("spokenPer10Min is 1 to 10".into()));
        }
        if !(1..=168).contains(&self.dns.retention_hours) {
            return Err(invalid("dns.retentionHours is 1 to 168".into()));
        }
        if !(1..=10).contains(&self.dns.session_minutes) {
            return Err(invalid("dns.sessionMinutes is 1 to 10".into()));
        }
        Ok(())
    }
}

/// What the detection rules run with: `netguard.enabled`, `detection`, and how long names are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detect {
    pub enabled: bool,
    pub cfg: DetectionConfig,
    pub names_days: u32,
    /// `netguard.dns` (N9).
    pub dns: DnsConfig,
}

impl Default for Detect {
    fn default() -> Self {
        Self { enabled: true, cfg: DetectionConfig::default(), names_days: 7, dns: DnsConfig::default() }
    }
}

/// The detection settings. A section that does not validate counts as the defaults (the loader refuses it anyway).
pub fn detect(s: &Settings) -> Detect {
    match s.section::<NetguardSection>("netguard") {
        Ok(n) if n.validate().is_ok() => Detect { enabled: n.enabled, cfg: n.detection, names_days: n.retention_days.names, dns: n.dns },
        _ => Detect::default(),
    }
}

/// `netguard.spoken` and `netguard.spokenPer10Min`; a section that does not validate counts as the defaults.
pub fn spoken(s: &Settings) -> (Spoken, usize) {
    match s.section::<NetguardSection>("netguard") {
        Ok(n) if n.validate().is_ok() => (n.spoken, n.spoken_per10_min as usize),
        _ => (Spoken::High, 3),
    }
}

impl BlockingConfig {
    fn check(&self) -> Result<(), String> {
        if !(1..=HARD_MAX_DAYS).contains(&self.max_days) {
            return Err(format!("blocking.maxDays is 1 to {HARD_MAX_DAYS}"));
        }
        if !(1..=self.max_days * 1440).contains(&self.default_minutes) {
            return Err("blocking.defaultMinutes is 1 to maxDays * 1440".into());
        }
        if !(1..=HARD_MAX_ENTRIES).contains(&self.max_entries) {
            return Err(format!("blocking.maxEntries is 1 to {HARD_MAX_ENTRIES}"));
        }
        if !(1..=HARD_PER_MINUTE).contains(&self.per_minute) {
            return Err(format!("blocking.perMinute is 1 to {HARD_PER_MINUTE}"));
        }
        if !(self.per_minute..=HARD_PER_HOUR).contains(&self.per_hour) {
            return Err(format!("blocking.perHour is perMinute to {HARD_PER_HOUR}"));
        }
        Ok(())
    }
}

/// The blocking settings the guard runs with. G5: the old `mikrotik.containment`, read nowhere before, is the default of
/// `blocking.enabled` when it is true and the new key is absent. A section that does not validate counts as blocking off.
pub fn blocking(s: &Settings) -> BlockingConfig {
    let Ok(section) = s.section::<NetguardSection>("netguard") else { return BlockingConfig::default() };
    if section.validate().is_err() {
        return BlockingConfig::default();
    }
    let mut b = section.blocking;
    let set = s.extra.get("netguard").and_then(|n| n.get("blocking")).and_then(|b| b.get("enabled")).is_some();
    if !set && s.extra.get("mikrotik").and_then(|m| m.get("containment")).and_then(Value::as_bool) == Some(true) {
        b.enabled = true;
    }
    b
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn with(v: Value) -> Settings {
        let mut s = Settings::defaults();
        s.patch(v).unwrap();
        s
    }

    #[test]
    fn off_by_default_and_the_old_containment_key_is_its_default() {
        assert_eq!(blocking(&Settings::defaults()), BlockingConfig::default());
        assert!(!blocking(&Settings::defaults()).enabled);
        assert!(blocking(&with(json!({"mikrotik": {"containment": true}}))).enabled);
        assert!(!blocking(&with(json!({"mikrotik": {"containment": true}, "netguard": {"blocking": {"enabled": false}}}))).enabled);
        assert!(blocking(&with(json!({"netguard": {"blocking": {"enabled": true}}}))).enabled);
    }

    #[test]
    fn caps_past_the_hard_caps_and_unknown_keys_are_refused() {
        let mut s = Settings::defaults();
        for bad in [
            json!({"netguard": {"blocking": {"maxDays": 31}}}),
            json!({"netguard": {"blocking": {"maxEntries": 1001}}}),
            json!({"netguard": {"blocking": {"perMinute": 21}}}),
            json!({"netguard": {"blocking": {"perHour": 201}}}),
            json!({"netguard": {"blocking": {"perMinute": 10, "perHour": 5}}}),
            json!({"netguard": {"blocking": {"defaultMinutes": 0}}}),
            json!({"netguard": {"blocking": {"autoTemporary": true}}}),
        ] {
            assert!(s.patch(bad.clone()).is_err(), "{bad}");
        }
        assert!(s.patch(json!({"netguard": {"blocking": {"maxDays": 30, "maxEntries": 1000}}})).is_ok());
    }

    /// Section 9 (N5): the spoken keys have their defaults, their range and a reader.
    #[test]
    fn spoken_keys_have_defaults_limits_and_a_reader() {
        assert_eq!(spoken(&Settings::defaults()), (Spoken::High, 3));
        assert_eq!(spoken(&with(json!({"netguard": {"spoken": "off", "spokenPer10Min": 10}}))), (Spoken::Off, 10));
        assert_eq!(spoken(&with(json!({"netguard": {"spoken": "review"}}))).0, Spoken::Review);
        let mut s = Settings::defaults();
        for bad in [json!({"netguard": {"spoken": "all"}}), json!({"netguard": {"spokenPer10Min": 0}}), json!({"netguard": {"spokenPer10Min": 11}}), json!({"netguard": {"spoken": true}})] {
            assert!(s.patch(bad.clone()).is_err(), "{bad}");
        }
    }

    /// Section 9 (N9): the DNS keys have their defaults, their range and a reader.
    #[test]
    fn dns_keys_have_defaults_limits_and_a_reader() {
        assert_eq!(detect(&Settings::defaults()).dns, DnsConfig { enabled: false, retention_hours: 24, session_minutes: 10 });
        // The owner decided on sessions of at most 10 minutes (plans/network-guard.md, D5).
        assert_eq!(detect(&with(json!({"netguard": {"dns": {"enabled": true, "retentionHours": 168, "sessionMinutes": 10}}}))).dns, DnsConfig { enabled: true, retention_hours: 168, session_minutes: 10 });
        let mut s = Settings::defaults();
        for bad in [json!({"netguard": {"dns": {"retentionHours": 0}}}), json!({"netguard": {"dns": {"retentionHours": 169}}}), json!({"netguard": {"dns": {"sessionMinutes": 11}}}), json!({"netguard": {"dns": {"sessionMinutes": 60}}}), json!({"netguard": {"dns": {"sessionMinutes": 0}}}), json!({"netguard": {"dns": {"port": 53}}})] {
            assert!(s.patch(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn detection_keys_have_defaults_limits_and_consumers() {
        assert_eq!(detect(&Settings::defaults()), Detect::default());
        assert!(detect(&Settings::defaults()).enabled);
        let s = with(json!({"netguard": {"enabled": false, "detection": {"miningPorts": [1234], "poolDomains": ["pool.example"], "uploadMiB": 10, "disabled": ["guard-block-leak"]}, "retentionDays": {"names": 3}}}));
        let d = detect(&s);
        assert_eq!((d.enabled, d.cfg.mining_ports.clone(), d.cfg.pool_domains.clone(), d.cfg.upload_mib, d.cfg.disabled.clone(), d.names_days), (false, vec![1234], vec!["pool.example".to_string()], 10, vec!["guard-block-leak".to_string()], 3));
        let mut s = Settings::defaults();
        for bad in [
            json!({"netguard": {"detection": {"miningPorts": [3333, 70000]}}}),
            json!({"netguard": {"detection": {"miningPorts": [0]}}}),
            json!({"netguard": {"detection": {"miningPorts": (1..=65).collect::<Vec<u32>>()}}}),
            json!({"netguard": {"detection": {"poolDomains": ["bad name.example"]}}}),
            json!({"netguard": {"detection": {"poolDomains": ["a..b"]}}}),
            json!({"netguard": {"detection": {"uploadMiB": 9}}}),
            json!({"netguard": {"detection": {"uploadMiB": 100001}}}),
            json!({"netguard": {"detection": {"disabled": ["guard-nope"]}}}),
            json!({"netguard": {"detection": {"keywords": ["coin"]}}}),
            json!({"netguard": {"retentionDays": {"names": 0}}}),
            json!({"netguard": {"retentionDays": {"names": 31}}}),
        ] {
            assert!(s.patch(bad.clone()).is_err(), "{bad}");
        }
        assert!(s.patch(json!({"netguard": {"detection": {"miningPorts": [65535], "uploadMiB": 100000}, "retentionDays": {"names": 30}}})).is_ok());
    }
}
