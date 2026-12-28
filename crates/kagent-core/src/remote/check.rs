//! May this mode start on this address? (remote.md sections 4.1, 4.3 and 4.4, statuses 10 to 19 and 27, in the order of the table.)

use std::net::IpAddr;

use super::{classify, AddressClass, Mode, Refusal, RemoteSection, ACKNOWLEDGEMENT};

/// What the check knows beside the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Around {
    /// Under `KAGENT_HOME` (a throwaway instance of a test) loopback counts as a private address; nowhere else.
    pub under_kagent_home: bool,
    pub daemon_port: u16,
}

impl Around {
    /// From the environment of this process. An empty `KAGENT_HOME` is none.
    pub fn of_this_process() -> Self {
        let under_kagent_home = std::env::var_os("KAGENT_HOME").is_some_and(|v| !v.is_empty());
        Self { under_kagent_home, daemon_port: super::settings::daemon_port(under_kagent_home, std::env::var("KAGENT_PORT").ok().as_deref()) }
    }

    fn class(&self, ip: IpAddr) -> AddressClass {
        match classify(ip) {
            AddressClass::Loopback if self.under_kagent_home => AddressClass::Private,
            c => c,
        }
    }
}

/// Where the Gateway listens: the one address and port that passed the check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listen {
    pub mode: Mode,
    pub address: IpAddr,
    pub port: u16,
    /// What the phone connects to.
    pub advertise: String,
    /// Where the pairing listener may open, if anywhere.
    pub pairing: Option<IpAddr>,
    pub pairing_port: u16,
    pub sources: SourceRule,
}

/// Which source addresses a connection may come from (section 4.1, rule 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceRule {
    pub mode: Mode,
    pub around: Around,
}

impl SourceRule {
    /// `lan` and `vpn` take a source only of a class they take for `address`; `public` takes every source.
    pub fn takes(&self, source: IpAddr) -> bool {
        match self.mode {
            Mode::Off => false,
            Mode::Public => true,
            Mode::Lan | Mode::Vpn => fits(self.mode, source, self.around.class(source)).is_ok(),
        }
    }
}

/// The column of the table of section 4.3 for one address, without the acknowledgement and `advertise`.
fn fits(mode: Mode, ip: IpAddr, class: AddressClass) -> Result<(), Refusal> {
    match (class, mode) {
        (_, Mode::Off) => Err(Refusal::Off),
        (AddressClass::Loopback, _) => Err(Refusal::Loopback(ip)),
        (AddressClass::LinkLocal | AddressClass::Other, _) => Err(Refusal::Unusable(ip)),
        (_, Mode::Public) | (AddressClass::Private, _) | (AddressClass::CarrierShared, Mode::Vpn) => Ok(()),
        (AddressClass::Wildcard, _) => Err(Refusal::Wildcard(ip, mode)),
        (AddressClass::Global, _) => Err(Refusal::Public(ip, mode)),
        (AddressClass::CarrierShared, _) => Err(Refusal::CarrierShared(ip)),
    }
}

/// Where the Gateway listens with these settings, or the first condition that fails. `Refusal::Off` for mode `off`.
pub fn check(s: &RemoteSection, around: Around) -> Result<Listen, Refusal> {
    s.validate()?;
    let mode = s.mode;
    if mode == Mode::Off {
        return Err(Refusal::Off);
    }
    if s.address.is_empty() {
        return Err(Refusal::NoAddress(mode));
    }
    let address = s.address.parse::<IpAddr>().map_err(|_| Refusal::NotAnAddress(s.address.clone()))?.to_canonical();
    let class = around.class(address);
    fits(mode, address, class)?;
    if class == AddressClass::Wildcard && s.advertise.is_empty() {
        return Err(Refusal::NoAdvertise(mode));
    }
    if mode == Mode::Public && s.public_acknowledgement != ACKNOWLEDGEMENT {
        return Err(Refusal::NoAcknowledgement);
    }
    for port in [s.port, s.pairing_port] {
        if port == around.daemon_port {
            return Err(Refusal::PortTaken(port, "the daemon"));
        }
    }
    if s.port == s.pairing_port {
        return Err(Refusal::PortTaken(s.port, "pairing"));
    }
    let pairing = match (s.pairing_address.as_str(), mode) {
        ("", Mode::Lan) => Some(address),
        ("", _) => None,
        (text, _) => match text.parse::<IpAddr>().map(|ip| ip.to_canonical()) {
            Ok(ip) if around.class(ip) == AddressClass::Private => Some(ip),
            _ => return Err(Refusal::PairingAddress(text.to_string())),
        },
    };
    let advertise = if s.advertise.is_empty() { address.to_string() } else { s.advertise.clone() };
    Ok(Listen { mode, address, port: s.port, advertise, pairing, pairing_port: s.pairing_port, sources: SourceRule { mode, around } })
}
