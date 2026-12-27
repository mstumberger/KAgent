//! The refusal of a command that calls KAgent's own API (token-guard.md section 2; security work): the port the daemon has, as an
//! address on this machine. The digits alone are no address.

use std::sync::LazyLock;

use regex::Regex;

use super::boundary::{braces, INSTEAD};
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
    refusal_at(command, own_port())
}

pub fn refusal_at(command: &str, port: u16) -> Option<String> {
    let known = [("HOSTNAME", hostname())];
    let calls = variants(command, &known).iter().any(|text| {
        let line = line(text);
        // Another program of the line may call the address that this one prints (`echo URL | xargs curl`, `curl $(cat f)`).
        let fed = line.fed || line.cmds.iter().any(|c| CLIENTS.contains(&c.name.as_str()) && c.args.iter().any(|a| matches!(a.text.as_str(), "-K" | "--config" | "-i" | "--input-file" | "-")));
        line.cmds.iter().any(|c| calls(c, port, fed))
    });
    calls.then(|| format!("refused: this calls KAgent's own API (port {port} on this machine); through it a command could change KAgent's settings or approve its own requests. {INSTEAD}."))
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

fn calls(c: &Cmd, port: u16, fed: bool) -> bool {
    if SHOWS.contains(&c.name.as_str()) || (c.role() == Role::Prose && !fed && !c.sub) {
        // A redirect still opens it (`cat < /dev/tcp/127.0.0.1/...`).
        return c.reads.iter().chain(c.writes.iter().map(|(_, w)| w)).any(|w| addressed(&w.text, port));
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
    if addressed(&all, port) {
        return true;
    }
    // Host and port apart: `nc 127.0.0.1 7878`, `connect(("127.0.0.1", 7878))`, `"http://127.0.0.1:%d" % 7878`.
    let apart = c.role() == Role::Code || matches!(c.name.as_str(), "nc" | "ncat" | "netcat" | "telnet" | "socat") || (c.name == "curl" && c.args.iter().any(|a| a.text.starts_with("--resolve") || a.text.starts_with("--connect-to")));
    apart && all.split(|ch: char| !ch.is_ascii_alphanumeric()).any(|w| w == digits) && words(&all).any(|w| w != "0" && (local(w) || w.rsplit(':').next().is_some_and(|h| h != "0" && local(h))))
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|ch: char| ch.is_whitespace() || "\"'(),;/@=[]{}".contains(ch)).map(|w| w.trim_end_matches(':').split(":%").next().unwrap_or(w)).map(|w| w.split(":{").next().unwrap_or(w)).filter(|w| !w.is_empty())
}

/// `host:port` with a host of this machine, or bash's `/dev/tcp/host/port`.
fn addressed(text: &str, port: u16) -> bool {
    static AT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\[[0-9A-Fa-f:.%]+\]|[0-9A-Za-z_.-]+)\\?:([0-9]{1,5})(?:[^0-9]|$)").expect("static"));
    static DEV: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/dev/(?:tcp|udp)/([^/\s]+)/([0-9]{1,5})(?:[^0-9]|$)").expect("static"));
    let digits = port.to_string();
    // Every start: a match may swallow the host of the next one (`a:80:127.0.0.1:7878`).
    let mut from = 0;
    while let Some(m) = AT.captures_at(text, from) {
        let host = m.get(1).expect("group");
        if m[2].trim_start_matches('0') == digits && local(host.as_str()) {
            return true;
        }
        from = m.get(2).expect("group").start();
    }
    DEV.captures_iter(text).any(|m| m[2] == digits && local(&m[1]))
}

fn hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname").map(|h| h.trim().to_lowercase()).unwrap_or_default()
}

/// Whether `host` is this machine: a loopback address in any form `inet_aton` reads, `localhost`, or the machine's name.
fn local(host: &str) -> bool {
    let h = host.trim_matches(['[', ']']).trim_end_matches('.').to_lowercase();
    if h == "localhost" || h.ends_with(".localhost") || h == "localhost.localdomain" || h == "ip6-localhost" || h == "ip6-loopback" || (!h.is_empty() && h == hostname()) {
        return true;
    }
    if let Ok(v6) = h.split('%').next().unwrap_or(&h).parse::<std::net::Ipv6Addr>() {
        return v6.is_loopback() || v6.is_unspecified() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback() || v4.is_unspecified());
    }
    v4(&h).is_some_and(|n| n >> 24 == 127 || n == 0)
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
