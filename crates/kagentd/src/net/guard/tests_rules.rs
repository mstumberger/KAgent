//! The detection rules (network-guard.md section 10): each has a positive and a negative case. Fixtures are written from the
//! documentation, not recorded, with documentation addresses as the public ones.

use std::collections::HashMap;

use super::rules::{add_upload, flow_hits, Inputs, Trusted, Uploads};
use super::settings::DetectionConfig;
use super::targets::Prefix;
use crate::net::flows::Flow;
use crate::net::store::Agg;
use crate::watch::{Hit, Severity};

const MIB: u64 = 1024 * 1024;
const DEV: &str = "192.168.88.40";
const BUCKET: i64 = 100 * 86400;

struct World {
    cfg: DetectionConfig,
    trusted: Trusted,
    names: HashMap<String, Vec<String>>,
    blocks: Vec<(Prefix, i64)>,
    /// `(device, net)` -> first seen; a destination not listed is new (first seen now).
    seen: HashMap<(String, String), i64>,
}

fn world() -> World {
    let cfg = DetectionConfig { pool_domains: vec!["pool.example".into()], ..Default::default() };
    World { cfg, trusted: Trusted::default(), names: HashMap::new(), blocks: vec![], seen: HashMap::new() }
}

fn run(w: &World, agg: &Agg, up: &Uploads) -> Vec<Hit> {
    let names = |a: &str| w.names.get(a).cloned().unwrap_or_default();
    let first = |d: &str, n: &str| w.seen.get(&(d.to_string(), n.to_string())).copied().unwrap_or(BUCKET);
    let host = |ip: &str| if ip == DEV { "laptop".to_string() } else { String::new() };
    let inp = Inputs { cfg: &w.cfg, trusted: &w.trusted, names: &names, blocks: &w.blocks, dest_first_seen: &first, host: &host };
    flow_hits(agg, up, BUCKET, &inp)
}

fn agg(rows: &[(&str, &str, u16, u8, u64)]) -> Agg {
    rows.iter().map(|(d, r, p, pr, b)| ((d.to_string(), r.to_string(), *p, *pr), (*b, 1))).collect()
}

fn rules(h: &[Hit]) -> Vec<&'static str> {
    h.iter().map(|h| h.rule).collect()
}

#[test]
fn mining_port_to_a_public_address_alerts_and_the_negatives_do_not() {
    let w = world();
    let hits = run(&w, &agg(&[(DEV, "203.0.113.9", 3333, 6, 5000)]), &Uploads::new());
    assert_eq!(rules(&hits), ["guard-mining-port"]);
    assert_eq!((hits[0].severity, hits[0].key.as_str()), (Severity::Review, "mine:192.168.88.40"));
    assert!(hits[0].title.contains("'laptop' (192.168.88.40)") && hits[0].proposal.contains("Block 1 h") && hits[0].proposal.contains("never does either by itself"));
    // Negatives: a port not on the list, UDP, a LAN remote, a documentation-free port 443.
    for row in [(DEV, "203.0.113.9", 443, 6, 5000), (DEV, "203.0.113.9", 3333, 17, 5000), (DEV, "192.168.88.7", 3333, 6, 5000), (DEV, "127.0.0.1", 3333, 6, 5000)] {
        assert!(run(&w, &agg(&[row]), &Uploads::new()).is_empty(), "{row:?}");
    }
}

#[test]
fn a_pool_name_makes_the_port_alert_high_and_raises_the_pool_rule() {
    let mut w = world();
    w.names.insert("203.0.113.9".into(), vec!["xmr.pool.example".into()]);
    let hits = run(&w, &agg(&[(DEV, "203.0.113.9", 3333, 6, 5000)]), &Uploads::new());
    assert_eq!(rules(&hits), ["guard-pool-dns", "guard-mining-port"]);
    assert!(hits.iter().all(|h| h.severity == Severity::High));
    assert_eq!(hits[0].key, "pool:192.168.88.40:xmr.pool.example");
    // The pool rule needs no mining port: any traffic to an address with a pool name.
    let on_443 = run(&w, &agg(&[(DEV, "203.0.113.9", 443, 6, 5000)]), &Uploads::new());
    assert_eq!(rules(&on_443), ["guard-pool-dns"]);
}

#[test]
fn names_that_only_contain_the_word_are_not_pools() {
    let mut w = world();
    for (i, name) in ["liverpool.example", "coinbase.com", "threadpool", "pool.example.evil.test"].iter().enumerate() {
        w.names.insert(format!("203.0.113.{}", 20 + i), vec![name.to_string()]);
    }
    let rows: Vec<_> = (0..4).map(|i| (DEV, format!("203.0.113.{}", 20 + i), 443u16, 6u8, 100u64)).collect();
    let rows: Vec<(&str, &str, u16, u8, u64)> = rows.iter().map(|(d, r, p, pr, b)| (*d, r.as_str(), *p, *pr, *b)).collect();
    assert!(run(&w, &agg(&rows), &Uploads::new()).is_empty());
    // A label `stratum` is a pool by itself.
    w.names.insert("203.0.113.30".into(), vec!["stratum.anywhere.example".into()]);
    assert_eq!(rules(&run(&w, &agg(&[(DEV, "203.0.113.30", 443, 6, 100)]), &Uploads::new())), ["guard-pool-dns"]);
}

#[test]
fn a_name_from_the_router_is_cleaned_in_the_alert() {
    let mut w = world();
    w.cfg.pool_domains = vec!["pool.example".into()];
    // A name that the cache parser would have dropped can never get here; one with only odd case and a dot does.
    w.names.insert("203.0.113.9".into(), vec!["XMR.Pool.Example.".into()]);
    let h = &run(&w, &agg(&[(DEV, "203.0.113.9", 443, 6, 1)]), &Uploads::new())[0];
    assert!(h.title.contains("mining pool"));
    assert!(!h.title.contains('\n') && !h.evidence.contains('\n') && !h.evidence.contains('"'));
}

#[test]
fn the_trusted_list_is_checked_first() {
    let mut w = world();
    w.names.insert("203.0.113.9".into(), vec!["xmr.pool.example".into()]);
    let a = agg(&[(DEV, "203.0.113.9", 3333, 6, 5000)]);
    assert_eq!(run(&w, &a, &Uploads::new()).len(), 2);
    for trusted in ["203.0.113.9", "203.0.113.0/24", "pool.example", "xmr.pool.example", DEV] {
        w.trusted = Trusted::new(&[trusted.to_string()]);
        assert!(run(&w, &a, &Uploads::new()).is_empty(), "{trusted} is trusted");
    }
    w.trusted = Trusted::new(&["pool.example.other".to_string(), "203.0.113.10".to_string()]);
    assert_eq!(run(&w, &a, &Uploads::new()).len(), 2, "another name or address is not the trusted one");
    // And a trusted address raises no upload alert either.
    let mut up = Uploads::new();
    up.insert((DEV.into(), "203.0.113.9".into()), 500 * MIB);
    w.trusted = Trusted::new(&["203.0.113.9".to_string()]);
    assert!(run(&w, &Agg::new(), &up).is_empty());
}

#[test]
fn a_large_upload_to_a_destination_new_in_24_hours_alerts_once_over_the_limit() {
    let mut w = world();
    let mut up = Uploads::new();
    up.insert((DEV.into(), "203.0.113.9".into()), 60 * MIB);
    up.insert((DEV.into(), "203.0.113.77".into()), 60 * MIB); // the same /24: added up
    let hits = run(&w, &Agg::new(), &up);
    assert_eq!(rules(&hits), ["guard-upload-new-dest"]);
    assert_eq!((hits[0].key.as_str(), hits[0].severity), ("up:192.168.88.40:203.0.113.0/24", Severity::Review));
    assert!(hits[0].title.contains("120 MiB"), "{}", hits[0].title);
    // At the limit or under: nothing. A known destination (first seen two days ago): nothing.
    let mut small = Uploads::new();
    small.insert((DEV.into(), "203.0.113.9".into()), 100 * MIB);
    assert!(run(&w, &Agg::new(), &small).is_empty());
    w.seen.insert((DEV.into(), "203.0.113.0/24".into()), BUCKET - 2 * 86400);
    assert!(run(&w, &Agg::new(), &up).is_empty());
    w.seen.insert((DEV.into(), "203.0.113.0/24".into()), BUCKET - 3600);
    assert_eq!(run(&w, &Agg::new(), &up).len(), 1, "first seen an hour ago is still new");
    // The limit is the setting's.
    w.cfg.upload_mib = 200;
    assert!(run(&w, &Agg::new(), &up).is_empty());
}

#[test]
fn only_what_a_lan_device_sends_to_a_public_address_counts_as_upload() {
    let f = |s: &str, d: &str, bytes| Flow { src: s.parse().unwrap(), dst: d.parse().unwrap(), sport: 40000, dport: 443, proto: 6, bytes, packets: 1 };
    let mut up = Uploads::new();
    add_upload(&mut up, &f(DEV, "203.0.113.9", 10));
    add_upload(&mut up, &f("203.0.113.9", DEV, 9000)); // the reply: a download
    add_upload(&mut up, &f(DEV, "192.168.88.7", 77)); // LAN to LAN
    add_upload(&mut up, &f("8.8.8.8", "9.9.9.9", 5)); // transit
    assert_eq!(up, Uploads::from([((DEV.to_string(), "203.0.113.9".to_string()), 10)]));
}

#[test]
fn traffic_to_a_blocked_address_after_the_block_is_a_leak() {
    let mut w = world();
    w.blocks = vec![(Prefix::parse("203.0.113.9").unwrap(), BUCKET - 600)];
    let a = agg(&[(DEV, "203.0.113.9", 443, 6, 1000)]);
    let hits = run(&w, &a, &Uploads::new());
    assert_eq!((rules(&hits), hits[0].key.as_str(), hits[0].severity), (vec!["guard-block-leak"], "leak:203.0.113.9", Severity::Review));
    assert!(hits[0].proposal.contains("alert only"));
    assert!(run(&w, &agg(&[(DEV, "203.0.113.10", 443, 6, 1000)]), &Uploads::new()).is_empty(), "another address");
    w.blocks = vec![(Prefix::parse("203.0.113.9").unwrap(), BUCKET + 600)];
    assert!(run(&w, &a, &Uploads::new()).is_empty(), "a bucket from before the block is not a leak");
    w.blocks = vec![(Prefix::parse("203.0.113.0/24").unwrap(), BUCKET - 600)];
    assert_eq!(run(&w, &agg(&[(DEV, "203.0.113.200", 443, 6, 1)]), &Uploads::new()).len(), 1, "a blocked prefix");
}

#[test]
fn a_disabled_rule_is_silent_and_the_others_stay() {
    let mut w = world();
    w.names.insert("203.0.113.9".into(), vec!["xmr.pool.example".into()]);
    let a = agg(&[(DEV, "203.0.113.9", 3333, 6, 5000)]);
    w.cfg.disabled = vec!["guard-pool-dns".into()];
    assert_eq!(rules(&run(&w, &a, &Uploads::new())), ["guard-mining-port"]);
    w.cfg.disabled = vec!["guard-mining-port".into()];
    assert_eq!(rules(&run(&w, &a, &Uploads::new())), ["guard-pool-dns"]);
    w.cfg.mining_ports = vec![];
    w.cfg.disabled = vec![];
    assert_eq!(rules(&run(&w, &a, &Uploads::new())), ["guard-pool-dns"], "the port list is the setting's");
}
