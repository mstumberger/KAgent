//! Everything that is decided before the daemon is asked (remote.md section 4.4), in the order of the table: 25, 10, 0, 11 to 19, 27, 20, 21,
//! 22. A refused start writes nothing.

use std::path::PathBuf;

use chrono::{DateTime, Utc};
use kagent_core::remote::{check, Around, Listen, Refusal, RemoteSection};

use crate::control::GatewayKey;
use crate::files::Folder;
use crate::identity::{self, Identity};

/// The daemon writes the Gateway key here (section 6.1).
pub const KEY_FILE: &str = "gateway-key.secret";

/// Where and as whom the Gateway runs.
pub struct Place {
    /// KAgent's config folder.
    pub config: PathBuf,
    pub around: Around,
    pub uid: u32,
}

/// All that a listener needs.
#[derive(Debug)]
pub struct Ready {
    pub listen: Listen,
    pub identity: Identity,
    pub key: GatewayKey,
}

/// The user this process acts as, from the kernel (never from `/proc`, which can be missing). Root by either id counts as root.
pub fn effective_uid() -> u32 {
    // SAFETY: both calls take nothing, cannot fail and touch no memory.
    let (real, effective) = unsafe { (libc::getuid(), libc::geteuid()) };
    if real == 0 {
        0
    } else {
        effective
    }
}

pub fn prepare(place: &Place, now: DateTime<Utc>) -> Result<Ready, Refusal> {
    if place.uid == 0 {
        return Err(Refusal::Root);
    }
    let path = place.config.join("settings.json");
    let text = std::fs::read(&path).map_err(|e| Refusal::Settings(format!("{}: {}", path.display(), e.kind())))?;
    let section = RemoteSection::from_settings(&text)?;
    let listen = check(&section, place.around)?;

    let theirs = identity::of_the_owner(&section.cert_file, &section.key_file, now)?;
    let folder = Folder { path: place.config.join("gateway"), uid: place.uid };
    folder.check()?;
    let own = match theirs {
        Some(_) => None,
        None => Some(identity::look(&folder, &identity::GATEWAY, now)?),
    };
    let device_ca = identity::look(&folder, &identity::DEVICE_CA, now)?;
    let key = folder.read(KEY_FILE)?.as_deref().and_then(GatewayKey::parse).ok_or(Refusal::NoKey)?;

    // Nothing refuses from here on but a disk that cannot be written.
    device_ca.settle(&folder, now)?;
    let identity = match (theirs, own) {
        (Some(id), _) => id,
        (None, Some(own)) => own.settle(&folder, now)?,
        (None, None) => return Err(Refusal::Certificate("there is none".into())),
    };
    Ok(Ready { listen, identity, key })
}
