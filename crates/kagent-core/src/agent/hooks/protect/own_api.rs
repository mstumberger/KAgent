//! The refusal of a command that calls KAgent's own API (token-guard.md section 2; security work): the port the daemon has, as an
//! address on this machine. The digits alone are no address. The Gateway's ports lead to the same API (remote.md section 3.3).

use std::net::{IpAddr, Ipv6Addr};
use std::sync::LazyLock;

use regex::Regex;

use super::boundary::{braces, INSTEAD};
use super::gateway;
use crate::safety::shape::{line, variants, Cmd, Role, MESSAGES};

/// The port of the API: 7878, or `KAGENT_PORT` for an instance under `KAGENT_HOME`. Without `KAGENT_HOME` the variable is ignored: the
/// owner's daemon always answers on 7878.
pub fn own_port() -> u16 {
    if std::env::var_os("KAGENT_HOME").is_some() {
        if let Some(p) = std::env::var("KAGENT_PORT").ok().and_then(|p| p.parse::<u16>().ok()).filter(|p| *p >= 1024) {
            return p;
        }
    }
    7878
}

/// Programs that print, search or show texts and ports and open no connection to the address they name.
const SHOWS: &[&str] = &["ss", "lsof", "netstat", "fuser", "cat", "head", "tail", "less", "ls", "sort", "uniq", "wc", "sed", "tee", "diff", "stat", "ps", "pgrep", "test", "[", "[[", "journalctl"];

/// Why `command` is refused for calling KAgent's own API.
pub fn refusal(command: &str) -> Option<String> {
    refusal_at(command, own_port()).or_else(|| gateway_refusal(command))
}

/// Whether a host is one that the port in question answers on.
type Here = fn(&str) -> bool;

/// Why `command` is refused for calling the Gateway, which passes requests on to the API.
fn gateway_refusal(command: &str) -> Option<String> {
    let port = gateway::ports().into_iter().find(|p| reaches(command, *p, gateway::answers_on))?;
    Some(format!("refused: this calls KAgent's Gateway (port {port}), the door of the owner's phone to KAgent's own API; through it a command could change KAgent's settings or approve its own requests. {INSTEAD}."))
}

pub fn refusal_at(command: &str, port: u16) -> Option<String> {
    reaches(command, port, local).then(|| format!("refused: this calls KAgent's own API (port {port} on this machine); through it a command could change KAgent's settings or approve its own requests. {INSTEAD}."))
}

fn reaches(command: &str, port: u16, here: Here) -> bool {
    let known = [("HOSTNAME", hostname())];
    variants(command, &known).iter().any(|text| {
        let line = line(text);
        // Another program of the line may call the address that this one prints (`echo URL | xargs curl`, `curl $(cat f)`).
        let fed = line.fed || line.cmds.iter().any(|c| CLIENTS.contains(&c.name.as_str()) && c.args.iter().any(|a| matches!(a.text.as_str(), "-K" | "--config" | "-i" | "--input-file" | "-")));
        line.cmds.iter().any(|c| calls(c, port, here, fed))
    })
}

const CLIENTS: &[&str] = &["curl", "wget", "aria2c", "nc", "ncat", "netcat", "socat"];

/// Clients that read `:7878/path` as a path on this machine.
const HOSTLESS: &[&str] = &["http", "https", "httpie", "xh", "xhs"];

/// `text`, and what its braces and number ranges write out (`localhost:{7878,1}`, curl's own `[7870-7880]`).
fn written_out(text: &str, port: u16) -> String {
    static RANGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\[{]([0-9]{1,5})(?:\.\.|-)([0-9]{1,5})(?:(?:\.\.|:)[0-9]+)?[\]}]").expect("static"));
    if text.len() > 2000 || !text.contains(['{', '[']) {
        return text.to_string();
    }
    let ranges = RANGE.replace_all(text, |c: &regex::Captures| {
        let (a, b) = (c[1].parse::<u32>().unwrap_or(0), c[2].parse::<u32>().unwrap_or(0));
        let (a, b) = (a.min(b), a.max(b));
        let port = u32::from(port);
        let mut all: Vec<String> = (a..=b).take(32).map(|n| n.to_string()).collect();
        all.push(if (a..=b).contains(&port) { port.to_string() } else { a.to_string() });
        format!("{{{}}}", all.join(","))
    });
    std::iter::once(text.to_string()).chain(braces(&ranges)).collect::<Vec<_>>().join(" ")
}

fn calls(c: &Cmd, port: u16, here: Here, fed: bool) -> bool {
    if SHOWS.contains(&c.name.as_str()) || (c.role() == Role::Prose && !fed && !c.sub) {
        // A redirect still opens it (`cat < /dev/tcp/127.0.0.1/...`).
        return c.reads.iter().chain(c.writes.iter().map(|(_, w)| w)).any(|w| addressed(&w.text, port, here));
    }
    let mut texts: Vec<&str> = c.before.iter().chain(c.args.iter().enumerate().filter(|(i, _)| fed || c.role() == Role::Prose || !c.prose(*i)).map(|(_, w)| w)).chain(&c.reads).chain(c.writes.iter().map(|(_, w)| w)).map(|w| w.text.as_str()).collect();
    if c.role() == Role::Code || !(MESSAGES.contains(&c.name.as_str()) || matches!(c.name.as_str(), "patch" | "mail")) {
        texts.extend(c.inputs.iter().map(String::as_str));
    }
    let digits = port.to_string();
    if HOSTLESS.contains(&c.name.as_str()) && texts.iter().filter_map(|t| t.strip_prefix(':')?.strip_prefix(digits.as_str())).any(|rest| rest.is_empty() || rest.starts_with(['/', '?'])) {
        return true;
    }
    let all = texts.iter().map(|t| written_out(t, port)).collect::<Vec<_>>().join(" ");
    if addressed(&all, port, here) {
        return true;
    }
    // Host and port apart: `nc 127.0.0.1 7878`, `connect(("127.0.0.1", 7878))`, `"http://127.0.0.1:%d" % 7878`.
    let apart = c.role() == Role::Code || matches!(c.name.as_str(), "nc" | "ncat" | "netcat" | "telnet" | "socat") || (c.name == "curl" && c.args.iter().any(|a| a.text.starts_with("--resolve") || a.text.starts_with("--connect-to")));
    apart && all.split(|ch: char| !ch.is_ascii_alphanumeric()).any(|w| w == digits) && words(&all).any(|w| w != "0" && (here(w) || w.rsplit(':').next().is_some_and(|h| h != "0" && here(h))))
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|ch: char| ch.is_whitespace() || "\"'(),;/@=[]{}".contains(ch)).map(|w| w.trim_end_matches(':').split(":%").next().unwrap_or(w)).map(|w| w.split(":{").next().unwrap_or(w)).filter(|w| !w.is_empty())
}

/// `host:port` with a host the port answers on, or bash's `/dev/tcp/host/port`.
fn addressed(text: &str, port: u16, here: Here) -> bool {
    static AT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\[[0-9A-Fa-f:.%]+\]|[0-9A-Za-z_.-]+)\\?:([0-9]{1,5})(?:[^0-9]|$)").expect("static"));
    static DEV: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/dev/(?:tcp|udp)/([^/\s]+)/([0-9]{1,5})(?:[^0-9]|$)").expect("static"));
    let digits = port.to_string();
    // Every start: a match may swallow the host of the next one (`a:80:127.0.0.1:7878`).
    let mut from = 0;
    while let Some(m) = AT.captures_at(text, from) {
        let host = m.get(1).expect("group");
        if m[2].trim_start_matches('0') == digits && here(host.as_str()) {
            return true;
        }
        from = m.get(2).expect("group").start();
    }
    DEV.captures_iter(text).any(|m| m[2] == digits && here(&m[1]))
}

pub(super) fn hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname").map(|h| h.trim().to_lowercase()).unwrap_or_default()
}

/// Whether `host` is this machine: a loopback address in any form `inet_aton` reads, `localhost`, or the machine's name.
pub(super) fn local(host: &str) -> bool {
    let h = plain(host);
    if h == "localhost" || h.ends_with(".localhost") || h == "localhost.localdomain" || h == "ip6-localhost" || h == "ip6-loopback" || (!h.is_empty() && h == hostname()) {
        return true;
    }
    match ip(&h) {
        Some(IpAddr::V6(v6)) => v6.is_loopback() || v6.is_unspecified(),
        Some(IpAddr::V4(v4)) => v4.is_loopback() || v4.is_unspecified(),
        None => false,
    }
}

/// A host as it is compared: without its brackets and its last dot, in small letters.
pub(super) fn plain(host: &str) -> String {
    host.trim_matches(['[', ']']).trim_end_matches('.').to_lowercase()
}

/// The address a (`plain`) host is written as: IPv6 without its zone, an IPv4 one also in the forms of `v4` and mapped into IPv6.
pub(super) fn ip(h: &str) -> Option<IpAddr> {
    match h.split('%').next().unwrap_or(h).parse::<Ipv6Addr>() {
        Ok(v6) => Some(v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4)),
        Err(_) => v4(h).map(|n| IpAddr::V4(n.into())),
    }
}

/// An IPv4 address in the forms `inet_aton` reads: `127.0.0.1`, `127.1`, `2130706433`, `0x7f.1`, `0177.0.0.1`.
fn v4(h: &str) -> Option<u32> {
    let parts: Vec<u32> = h
        .split('.')
        .map(|p| match p.strip_prefix("0x") {
            Some(x) => u32::from_str_radix(x, 16).ok(),
            None if p.len() > 1 && p.starts_with('0') => u32::from_str_radix(p, 8).ok(),
            None => p.parse().ok(),
        })
        .collect::<Option<_>>()?;
    let (last, head) = parts.split_last()?;
    if head.len() > 3 || head.iter().any(|p| *p > 255) {
        return None;
    }
    // A number of one digit is `0` or a plain word of a text, never a loopback address but for `0` itself.
    let high = head.iter().enumerate().fold(0u32, |n, (i, p)| n | p << (24 - 8 * i));
    Some(high | last)
}
