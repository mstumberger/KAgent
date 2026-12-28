//! Why the Gateway does not start: one status and one sentence each (remote.md section 4.4). The daemon answers a save with the same
//! sentence. Text that comes from the settings or from a file name is shown on one line, without control characters and cut.

use std::net::IpAddr;

use super::Mode;

/// What makes a file of `<config>/gateway/` unsafe (status 21).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unsafe {
    Link,
    NotOwned,
    Readable,
    /// A pipe, a device or a folder where a file belongs.
    NotAFile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    Root,
    Settings(String),
    /// `mode off`: no fault, nothing is started (status 0).
    Off,
    NoAddress(Mode),
    /// A wildcard address without `advertise`.
    NoAdvertise(Mode),
    NotAnAddress(String),
    Wildcard(IpAddr, Mode),
    Loopback(IpAddr),
    Unusable(IpAddr),
    Public(IpAddr, Mode),
    CarrierShared(IpAddr),
    NoAcknowledgement,
    /// The port, and who has it in the settings: `the daemon` or `pairing`.
    PortTaken(u16, &'static str),
    Certificate(String),
    UnsafeFile(String, Unsafe),
    NoKey,
    CannotListen(IpAddr, u16, String),
    KeyRefused,
    NoDaemon(u16),
    PairingAddress(String),
}

impl Refusal {
    /// The exit status of the Gateway.
    pub fn status(&self) -> u8 {
        match self {
            Refusal::Off => 0,
            Refusal::Settings(_) => 10,
            Refusal::NoAddress(_) | Refusal::NoAdvertise(_) => 11,
            Refusal::NotAnAddress(_) => 12,
            Refusal::Wildcard(..) => 13,
            Refusal::Loopback(_) => 14,
            Refusal::Unusable(_) => 15,
            Refusal::Public(..) => 16,
            Refusal::CarrierShared(_) => 17,
            Refusal::NoAcknowledgement => 18,
            Refusal::PortTaken(..) => 19,
            Refusal::Certificate(_) => 20,
            Refusal::UnsafeFile(..) => 21,
            Refusal::NoKey => 22,
            Refusal::CannotListen(..) => 23,
            Refusal::KeyRefused => 24,
            Refusal::Root => 25,
            Refusal::NoDaemon(_) => 26,
            Refusal::PairingAddress(_) => 27,
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Root => write!(f, "refused: the Gateway never runs as root. Start it as the owner."),
            Refusal::Settings(why) => write!(f, "refused: the remote-access settings cannot be read: {}.", one_line(why)),
            Refusal::Off => write!(f, "Remote access is off: nothing was started."),
            Refusal::NoAddress(m) => write!(f, "refused: mode {m} needs an address: set it in Settings -> Remote access."),
            Refusal::NoAdvertise(m) => write!(f, "refused: mode {m} needs the address the phone connects to: set it in Settings -> Remote access."),
            Refusal::NotAnAddress(a) => write!(f, "refused: \"{}\" is not an IP address.", one_line(a)),
            Refusal::Wildcard(a, m) => write!(f, "refused: {a} means every network of this machine. Mode {m} listens on one private address only."),
            Refusal::Loopback(a) => write!(f, "refused: {a} is this machine itself: no phone can reach it."),
            Refusal::Unusable(a) => write!(f, "refused: {a} is not an address the Gateway can use."),
            Refusal::Public(a, m) => write!(f, "refused: {a} is a public address. Mode {m} takes private addresses only."),
            Refusal::CarrierShared(a) => write!(f, "refused: {a} is a shared carrier or VPN address. Mode lan does not take it; mode vpn does."),
            Refusal::NoAcknowledgement => write!(f, "refused: mode public needs the acknowledgement: publicAcknowledgement is missing or not the exact sentence."),
            Refusal::PortTaken(p, who) => write!(f, "refused: port {p} is already used by {who} in the settings."),
            Refusal::Certificate(why) => write!(f, "refused: the certificate files cannot be used: {}.", one_line(why)),
            Refusal::UnsafeFile(path, why) => {
                let why = match why {
                    Unsafe::Link => "a link",
                    Unsafe::NotOwned => "not owned by you",
                    Unsafe::Readable => "readable by others",
                    Unsafe::NotAFile => "not a plain file",
                };
                write!(f, "refused: {} is not safe: {why}.", one_line(path))
            }
            Refusal::NoKey => write!(f, "refused: there is no Gateway key: issue one in Settings -> Remote access."),
            Refusal::CannotListen(a, p, why) => write!(f, "refused: cannot listen on {}: {}.", std::net::SocketAddr::new(*a, *p), one_line(why)),
            Refusal::KeyRefused => write!(f, "refused: KAgent does not accept this Gateway key: issue a new one in Settings -> Remote access."),
            Refusal::NoDaemon(p) => write!(f, "refused: KAgent does not answer on 127.0.0.1:{p}."),
            Refusal::PairingAddress(a) => write!(f, "refused: the pairing address {} is not a private address.", one_line(a)),
        }
    }
}

impl std::error::Error for Refusal {}

/// `text` on one line: control characters become a space, at most 200 characters.
pub fn one_line(text: &str) -> String {
    let mut out: String = text.chars().take(200).map(|c| if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') { ' ' } else { c }).collect();
    if text.chars().nth(200).is_some() {
        out.push_str("...");
    }
    out
}
