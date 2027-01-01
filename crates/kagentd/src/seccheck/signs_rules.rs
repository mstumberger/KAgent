//! The table of the attack signs (security-checks.md section 19.4, alerts.md section 7): one row a rule with its severity, window,
//! threshold, ATT&CK ids and fixed sentence. Every number a rule counts to stands here.

use crate::watch::Severity;

pub const PROBE_BURST: &str = "srv-probe-burst";
pub const LOGIN_SPRAY: &str = "srv-login-spray";
pub const LOGIN_AFTER: &str = "srv-login-after-failures";
pub const OBJECT_WALK: &str = "srv-object-walk";
pub const MULTI_STAGE: &str = "srv-multi-stage";
pub const PERSISTS: &str = "srv-persists-after-refusal";
pub const DECOY: &str = "srv-decoy-touch";

/// The numbers of one walk lie within this.
pub const OBJECT_SPAN: u64 = 200;
/// The stages of `srv-multi-stage`: how much of each makes it one.
pub const STAGE_LOOKS: usize = 5;
pub const STAGE_LISTINGS: usize = 3;
pub const STAGE_PROBES: usize = 5;
pub const STAGE_LOGINS: usize = 3;

#[derive(Debug)]
pub struct Rule {
    pub id: &'static str,
    pub severity: Severity,
    /// Seconds.
    pub window: u64,
    /// What is counted to; `srv-multi-stage`: stages; `srv-persists-after-refusal`: refusals, and as many requests after them.
    pub threshold: usize,
    /// Our mapping, not MITRE's.
    pub attack: &'static [&'static str],
    pub says: &'static str,
    /// A fixed title, for the rules of this PC; a server's title holds its label and counts.
    pub title: &'static str,
}

const fn rule(id: &'static str, severity: Severity, window: u64, threshold: usize, attack: &'static [&'static str], says: &'static str) -> Rule {
    Rule { id, severity, window, threshold, attack, says, title: "" }
}

pub const HOST_PROXY_CA: &str = "host-proxy-ca";
pub const HOST_ATTACK_TOOL: &str = "host-attack-tool";
pub const TOOL_LEAD: &str = "tool-artex-marker";
pub const HOST_STUCK: &str = "host-signs-stuck";
pub const HOST_STUCK_TITLE: &str = "This PC: a look for attack signs did not finish";
pub const HOST_STUCK_SAYS: &str = "A look at this computer for attack signs did not finish within a minute, perhaps at a file of a mount that does not answer. No other look starts until it does.";
pub const HOST_MORE: &str = "host-signs-more";
pub const HOST_MORE_TITLE: &str = "This PC: more finds than are told one by one";
pub const HOST_MORE_SAYS: &str = "More things of this kind were found than are told one by one.";
/// The second sentence of `host-signs-more`.
pub const HOST_BEYOND_TITLE: &str = "This PC: not every process was looked at";
pub const HOST_BEYOND_SAYS: &str = "More programs run than one look takes: some were not looked at. Those of your own user are taken first.";

/// The rules of this PC (section 19.7): the window is the time between two looks.
pub const HOST_RULES: [Rule; 3] = [Rule {
    id: HOST_PROXY_CA,
    severity: Severity::Review,
    window: 300,
    threshold: 1,
    attack: &["T1557", "T1553.004"],
    says: "A program on this computer trusts a certificate that is not one of the system's. Whoever holds its key can read and change the program's encrypted traffic.",
    title: "This PC: a program trusts an interception certificate",
}, Rule {
    id: HOST_ATTACK_TOOL,
    severity: Severity::Review,
    window: 300,
    // Kinds of marker.
    threshold: 2,
    attack: &["T1588.002"],
    says: "Two or more kinds of the default signs of a known attack tool are on this computer. These are defaults anyone can change, and other programs use the same port: a lead, not proof.",
    title: "This PC: the defaults of a known attack tool",
}, Rule {
    id: TOOL_LEAD,
    severity: Severity::Info,
    window: 300,
    threshold: 1,
    attack: &["T1588.002"],
    says: "One kind of the default signs of a known attack tool is on this computer. These are defaults anyone can change, and other programs use the same port: a lead, not proof.",
    title: "This PC: one default sign of a known attack tool",
}];

pub const RULES: [Rule; 7] = [
    rule(PROBE_BURST, Severity::Review, 300, 30, &["T1595.003"], "One address asked for many paths that are not there or that a site must not serve."),
    rule(LOGIN_SPRAY, Severity::High, 600, 8, &["T1110.003"], "Logins fail for many accounts from one address, or for one account from many addresses."),
    rule(LOGIN_AFTER, Severity::High, 600, 10, &["T1110", "T1078"], "A login succeeded from an address that had failed many times just before. A password may have been guessed."),
    rule(OBJECT_WALK, Severity::High, 300, 20, &["T1190"], "One address asked for one record after the other by its number, mostly refused or missing: it may be looking for records it should not see."),
    rule(MULTI_STAGE, Severity::High, 600, 3, &["T1595", "T1110"], "One address probed for paths a site must not serve and did other things an attacker does: looking around, listing folders, being refused at the login."),
    rule(PERSISTS, Severity::Review, 600, 20, &["T1595"], "One address goes on after it was refused many times."),
    rule(DECOY, Severity::High, 600, 1, &["T1595"], "A decoy path of this server was asked for. Nothing links to it and no honest visitor asks for it: most likely someone is looking for hidden things."),
];

/// Ids and names as attack.mitre.org had them on 2026-12-30 (content v20.2).
pub const ATTACK: [(&str, &str); 9] = [
    ("T1595", "Active Scanning"),
    ("T1595.003", "Active Scanning: Wordlist Scanning"),
    ("T1110", "Brute Force"),
    ("T1110.003", "Brute Force: Password Spraying"),
    ("T1078", "Valid Accounts"),
    ("T1190", "Exploit Public-Facing Application"),
    ("T1557", "Adversary-in-the-Middle"),
    ("T1553.004", "Subvert Trust Controls: Install Root Certificate"),
    ("T1588.002", "Obtain Capabilities: Tool"),
];

pub fn rule_of(id: &str) -> &'static Rule {
    RULES.iter().chain(&HOST_RULES).find(|r| r.id == id).unwrap_or(&RULES[0])
}
