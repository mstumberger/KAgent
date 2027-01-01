//! The defaults of a known attack tool (security-checks.md section 19.7 H5 and H8): each kind of marker alone and each pair.

use super::host_tools::TOOLS;
use super::server_net;
use super::signs_rules::{HOST_ATTACK_TOOL, TOOL_LEAD};
use super::test_host::{EVERYWHERE, LOOPBACK};
use super::tests_host_pass::{desk, Desk};
use super::tests_server_rig::rows;
use crate::watch::Severity;

const LEAD: &str = "a lead, not proof";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Marker {
    Name,
    Listeners,
    Variables,
    /// Only the folder: a program beside it that carries no other marker is never looked at.
    Folder,
}

/// A desk with these markers. Process 10 carries the name, 11 the variables; the folder stands beside the program of both.
fn with(markers: &[Marker]) -> Desk {
    let d = desk();
    let has = |m| markers.contains(&m);
    let program = d.fake.dir.path().join("tool/bin");
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    d.fake.process(10, if has(Marker::Name) { "artex" } else { "other" }, &[]);
    d.fake.process(11, "worker", if has(Marker::Variables) { &[("ARTEX_LANG", "en")] } else { &[] });
    d.fake.exe(10, &program);
    d.fake.exe(11, &program);
    if has(Marker::Folder) {
        let data = d.fake.dir.path().join("tool/data");
        std::fs::create_dir_all(data.join("traffic")).unwrap();
        std::fs::create_dir_all(data.join("transcripts")).unwrap();
        std::fs::write(data.join("jwt.key"), "x").unwrap();
    }
    if has(Marker::Listeners) {
        d.fake.listeners(&[(LOOPBACK, 8787), (LOOPBACK, 8788)]);
    }
    d
}

fn found(d: &Desk) -> Vec<(String, Severity)> {
    d.pc.pass();
    d.raised().into_iter().map(|a| (a.rule, a.severity)).collect()
}

#[test]
fn one_kind_is_a_lead_two_are_the_tool_and_the_folder_alone_is_nothing() {
    use Marker::*;
    let lead = vec![(TOOL_LEAD.to_string(), Severity::Info)];
    let tool = vec![(HOST_ATTACK_TOOL.to_string(), Severity::Review)];
    assert_eq!(found(&with(&[])), []);
    for one in [Name, Listeners, Variables] {
        assert_eq!(found(&with(&[one])), lead, "{one:?}");
    }
    assert_eq!(found(&with(&[Folder])), []);
    for pair in [[Name, Listeners], [Name, Variables], [Name, Folder], [Listeners, Variables], [Listeners, Folder], [Variables, Folder]] {
        // The folder is found only through a name or a variable: beside the listeners alone it is one kind.
        let expected = if pair == [Listeners, Folder] { &lead } else { &tool };
        assert_eq!(&found(&with(&pair)), expected, "{pair:?}");
    }
}

#[test]
fn port_8787_alone_never_raises_and_neither_does_a_port_for_everyone() {
    for at in [&[(LOOPBACK, 8787)][..], &[(LOOPBACK, 8788)], &[(EVERYWHERE, 8787), (EVERYWHERE, 8788)]] {
        let d = with(&[]);
        d.fake.listeners(at);
        assert_eq!(found(&d), [], "{at:?}");
    }
    let d = with(&[Marker::Name]);
    d.fake.listeners(&[(LOOPBACK, 8787)]);
    assert_eq!(found(&d), [(TOOL_LEAD.to_string(), Severity::Info)]);
}

#[test]
fn a_folder_that_lacks_one_of_the_three_is_no_marker() {
    for missing in ["jwt.key", "traffic", "transcripts"] {
        let d = with(&[Marker::Name, Marker::Folder]);
        let path = d.fake.dir.path().join("tool/data").join(missing);
        if missing == "jwt.key" { std::fs::remove_file(path).unwrap() } else { std::fs::remove_dir(path).unwrap() }
        assert_eq!(found(&d), [(TOOL_LEAD.to_string(), Severity::Info)], "{missing}");
    }
}

#[test]
fn the_alert_says_it_is_a_lead_and_holds_names_ports_and_counts() {
    let d = with(&[Marker::Name, Marker::Listeners, Marker::Variables, Marker::Folder]);
    d.pc.pass();
    let a = d.raised().remove(0);
    assert_eq!(a.dedupe_key, "signs:host-attack-tool:this-pc:artex");
    assert!(a.cause.contains(LEAD) && a.proposal.is_empty(), "{}", a.cause);
    let text = a.evidence[0]["text"].as_str().unwrap();
    assert_eq!(text, "tool: artex\nkinds of sign: process name, local listeners, variables, program folder\nprocess: 'artex', process id 10\nprocess: 'worker', process id 11\nports on loopback: 8787, 8788\nvariables beginning ARTEX_: 1\nATT&CK (our mapping): T1588.002 Obtain Capabilities: Tool");
    let lead = with(&[Marker::Listeners]);
    lead.pc.pass();
    assert!(lead.raised()[0].cause.contains(LEAD) && lead.raised()[0].dedupe_key == "signs:tool-artex-marker:this-pc:artex");
    // A restarted process makes no second alert.
    std::fs::rename(d.fake.proc().join("10"), d.fake.proc().join("500")).unwrap();
    d.pc.pass();
    assert_eq!((d.raised().len(), d.raised()[0].count), (1, 1));
}

#[test]
fn a_server_with_both_local_ports_gets_one_finding_that_says_lead() {
    assert_eq!(TOOLS[0].ports, [8787, 8788]);
    let both = "tcp LISTEN 0 1 127.0.0.1:8787 0.0.0.0:*\ntcp LISTEN 0 1 [::1]:8788 [::]:*";
    let hits = server_net::listen(&rows(&[("listen", 0, both)])).hits;
    assert_eq!(hits.iter().map(|h| (h.severity, h.key.as_str())).collect::<Vec<_>>(), [("medium", "tool:artex")]);
    assert!(hits[0].caveat.contains(LEAD), "{}", hits[0].caveat);
    for not in ["tcp LISTEN 0 1 127.0.0.1:8787 0.0.0.0:*", "tcp LISTEN 0 1 127.0.0.1:8787 0.0.0.0:*\nudp UNCONN 0 0 127.0.0.1:8788 0.0.0.0:*", "tcp LISTEN 0 1 10.0.0.1:8787 0.0.0.0:*\ntcp LISTEN 0 1 10.0.0.1:8788 0.0.0.0:*"] {
        assert!(server_net::listen(&rows(&[("listen", 0, not)])).hits.is_empty(), "{not}");
    }
}
