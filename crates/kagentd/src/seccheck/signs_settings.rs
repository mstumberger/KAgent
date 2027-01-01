//! `settings.seccheck.signs` (security-checks.md section 19.1 G1, config.md section 38; security work): which servers are watched and
//! which addresses never alert. Part of the protected `seccheck` section: only the owner's window changes it.

use std::collections::HashSet;
use std::net::IpAddr;

use serde::{Deserialize, Serialize};

pub const SERVERS_MAX: usize = 20;
pub const TRUSTED_MAX: usize = 50;
/// Programs of this PC that `host-proxy-ca` does not judge, and the longest name of one.
pub const PROGRAMS_MAX: usize = 50;
pub const PROGRAM_LEN: usize = 15;
/// The widest networks that may be trusted: more would silence attacks from anyone.
pub const WIDEST_V4: u32 = 8;
pub const WIDEST_V6: u32 = 16;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignServer {
    /// The id of a target of the list.
    pub target: String,
    /// The web log then holds the proxy's address: the web rules are not judged.
    #[serde(default)]
    pub behind_proxy: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct SignsSection {
    pub servers: Vec<SignServer>,
    /// Addresses and networks that never alert.
    pub trusted: Vec<String>,
    /// Look at this PC (section 19.7). Left out while off, so that an older section keeps its seal.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub this_pc: bool,
    /// Process names that may trust a certificate of their own.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub trusted_programs: Vec<String>,
}

/// One address, or all that begin with the same bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Network {
    base: IpAddr,
    bits: u32,
}

/// The address as a number, and how many bits its family has.
fn number(address: IpAddr) -> (u128, u32) {
    match address {
        IpAddr::V4(a) => (u128::from(u32::from(a)), 32),
        IpAddr::V6(a) => (u128::from(a), 128),
    }
}

impl Network {
    pub fn parse(text: &str) -> Option<Self> {
        let (address, bits) = match text.split_once('/') {
            Some((a, b)) if !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit()) => (a, Some(b.parse::<u32>().ok()?)),
            Some(_) => return None,
            None => (text, None),
        };
        let base: IpAddr = address.parse().ok()?;
        let width = number(base).1;
        let bits = bits.unwrap_or(width);
        if bits > width {
            return None;
        }
        // Sources are kept as IPv4 where they are mapped, so an entry that means those is made IPv4 too.
        Some(match base {
            IpAddr::V6(a) if bits >= 96 && a.to_ipv4_mapped().is_some() => Self { base: a.to_canonical(), bits: bits - 96 },
            _ => Self { base, bits },
        })
    }

    fn too_wide(&self) -> bool {
        self.bits < if self.base.is_ipv4() { WIDEST_V4 } else { WIDEST_V6 }
    }

    /// An IPv6 source is its /64 (`signs_window::source_of`), so an entry never reaches less than that.
    pub fn holds(&self, address: IpAddr) -> bool {
        let ((a, width), (b, other)) = (number(self.base), number(address));
        let bits = if width == 128 { self.bits.min(64) } else { self.bits };
        // Every bit past the network's own is shifted away.
        width == other && a.checked_shr(width - bits).unwrap_or(0) == b.checked_shr(width - bits).unwrap_or(0)
    }
}

impl SignsSection {
    /// Left out of the settings file, so that a section sealed before this field existed keeps its seal.
    pub fn is_empty(&self) -> bool {
        self.servers.is_empty() && self.trusted.is_empty() && !self.this_pc && self.trusted_programs.is_empty()
    }

    pub fn server(&self, target: &str) -> Option<&SignServer> {
        self.servers.iter().find(|s| s.target == target)
    }

    /// An entry that does not parse would have failed the save: there is none.
    pub fn networks(&self) -> Vec<Network> {
        self.trusted.iter().filter_map(|t| Network::parse(t)).collect()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.servers.len() > SERVERS_MAX {
            return Err(format!("signs: at most {SERVERS_MAX} servers"));
        }
        if self.trusted.len() > TRUSTED_MAX {
            return Err(format!("signs: at most {TRUSTED_MAX} trusted addresses"));
        }
        if self.trusted_programs.len() > PROGRAMS_MAX {
            return Err(format!("signs: at most {PROGRAMS_MAX} trusted programs"));
        }
        let name = |p: &String| (1..=PROGRAM_LEN).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
        if let Some(i) = self.trusted_programs.iter().position(|p| !name(p)) {
            return Err(format!("signs: trusted program {} is not a process name of 1 to {PROGRAM_LEN} letters, digits, dots, hyphens or underscores", i + 1));
        }
        let mut targets = HashSet::new();
        for (i, s) in self.servers.iter().enumerate() {
            let id = s.target.strip_prefix("t_").is_some_and(|h| h.len() == 8 && h.bytes().all(|b| b.is_ascii_hexdigit()));
            if !id || !targets.insert(&s.target) {
                return Err(format!("signs: server {} is not a target's id, or is there twice", i + 1));
            }
        }
        for (i, entry) in self.trusted.iter().enumerate() {
            let Some(network) = Network::parse(entry) else {
                return Err(format!("signs: trusted entry {} is not an address or a network like 203.0.113.0/24", i + 1));
            };
            if network.too_wide() {
                return Err(format!(
                    "signs: trusted entry {} is too wide: it would silence attacks from a large part of the internet. A network is at least /{WIDEST_V4} (IPv4) or /{WIDEST_V6} (IPv6)",
                    i + 1
                ));
            }
        }
        Ok(())
    }
}
