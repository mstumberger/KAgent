//! A change of the network guard asked by the live model (network-guard.md sections 13.4 and 13.5): refused before anything is
//! asked when a click would be refused before any request; card only when the owner did not name the target himself in his own
//! words of this turn. Security work: the address the model passes may come from an alert, a DNS name or a tool result, which are
//! strangers' text; only the owner's input transcription can make it his.

use serde_json::Value;

use crate::net::guard::readback::{self, ReadBack};
use crate::net::Net;

/// What the live path does with a guard call before it asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    /// Refused with this reason; nothing is asked and nothing runs.
    Refused(String),
    /// The read-back may be asked out loud (in `full`).
    Ask,
    /// A card and a click only.
    CardOnly(&'static str),
}

/// The check of a guard call with the owner's words of this turn (`heard`).
pub fn check(net: &Net, tool: &str, args: &Value, heard: &str) -> Check {
    match readback::of(net, tool, args) {
        None => Check::Ask,
        Some(Err(why)) => Check::Refused(format!("not executed: {why}")),
        Some(Ok(rb)) if !rb.sayable || !named(heard, &rb) => Check::CardOnly(rb.verb),
        Some(Ok(_)) => Check::Ask,
    }
}

fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for w in text.to_lowercase().split(|c: char| !c.is_alphanumeric() && c != ':').filter(|w| !w.is_empty()) {
        // "203.0.113.9" and "203 dot 0 dot 113 dot 9" give the same numbers; "dot" and "pika" are only separators.
        if w != "dot" && w != "pika" {
            out.push(w.trim_matches(':').to_string());
        }
    }
    out
}

/// Whether the owner said the target himself (section 13.5): an IPv4 address as its four numbers in order, an IPv6 address or a MAC
/// as its text, or a device by every word of one of its names.
pub fn named(heard: &str, rb: &ReadBack) -> bool {
    let said = words(heard);
    let lower = heard.to_lowercase();
    let address = rb.address.to_lowercase();
    let by_address = match address.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(v4)) => {
            let octets: Vec<String> = v4.octets().iter().map(u8::to_string).collect();
            let numbers: Vec<&String> = said.iter().filter(|w| w.chars().all(|c| c.is_ascii_digit())).collect();
            numbers.windows(4).any(|w| w.iter().zip(&octets).all(|(a, b)| a.trim_start_matches('0') == b.trim_start_matches('0')))
        }
        Ok(_) => lower.contains(&address),
        Err(_) => false,
    };
    by_address
        || rb.names.iter().any(|name| {
            let want = words(name);
            !want.is_empty() && want.iter().all(|w| said.contains(w))
        })
}

/// The `[SAY]` frame for a guard call only a click confirms.
pub fn on_screen(verb: &str) -> String {
    format!("It is on the screen: click Allow to {verb} it, or Deny. A spoken yes does not count for this one.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rb(address: &str, names: &[&str]) -> ReadBack {
        ReadBack { summary: String::new(), sayable: true, verb: "block", address: address.into(), names: names.iter().map(|n| n.to_string()).collect() }
    }

    #[test]
    fn an_address_he_said_counts_with_dots_spaces_or_the_word_dot() {
        let b = rb("203.0.113.9", &[]);
        for heard in ["block 203.0.113.9 for an hour", "Block 203 0 113 9.", "block 203 dot 0 dot 113 dot 9 please", "blokiraj 203 pika 0 pika 113 pika 9"] {
            assert!(named(heard, &b), "{heard}");
        }
        for heard in ["block the address from that alert", "unblock it", "block 203.0.113.90", "block 3.0.113.9", "block 203.0.113", ""] {
            assert!(!named(heard, &b), "{heard}");
        }
        assert!(named("block 2001:db8::7", &rb("2001:db8::7", &[])));
    }

    #[test]
    fn a_device_counts_by_every_word_of_one_of_its_names() {
        let tv = rb("192.168.88.23", &["living-room-tv", "tv"]);
        assert!(named("quarantine the TV for an hour", &tv));
        assert!(named("quarantine the living room tv", &tv));
        assert!(named("quarantine 192.168.88.23", &tv));
        assert!(!named("quarantine the device from the alert", &tv));
        assert!(!named("quarantine the living room", &rb("192.168.88.23", &["living-room-tv"])));
        assert_eq!(on_screen("block"), "It is on the screen: click Allow to block it, or Deny. A spoken yes does not count for this one.");
    }
}
