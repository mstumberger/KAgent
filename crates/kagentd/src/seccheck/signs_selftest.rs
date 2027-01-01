//! The self test of the attack signs (security-checks.md section 10): built log lines, one set that must raise `srv-probe-burst` and one
//! that must not. Nothing is connected to.

use super::signs_class::Keys;
use super::signs_lines::{self, Parsed};
use super::signs_rules::{rule_of, PROBE_BURST};
use super::signs_window::Window;

fn raises(requests: usize) -> bool {
    let keys = Keys::default();
    let events = (0..requests).filter_map(|i| {
        let line = format!("203.0.113.9 - - [02/Jan/2026:10:00:00 +0000] \"GET /fixture-{i}x HTTP/1.1\" 404 10 \"-\" \"fixture\"");
        match signs_lines::web(line.as_bytes(), &keys, &Default::default()) {
            Parsed::Event(e) => Some(e),
            _ => None,
        }
    });
    let mut window = Window::default();
    window.add([], events.collect::<Vec<_>>());
    window.judge(false, &|_| false, 0).iter().any(|s| s.rule == PROBE_BURST)
}

pub fn run() -> String {
    let threshold = rule_of(PROBE_BURST).threshold;
    super::selftest::line("attack signs", raises(threshold), !raises(threshold - 1))
}
