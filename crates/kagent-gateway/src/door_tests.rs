//! Who is let in (remote.md section 5.4), by the check itself and through the listener.

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::{DateTime, TimeDelta, Utc};
use kagent_core::remote::wire::{DeviceKey, DeviceList, SessionState, ToDaemon, ToGateway};
use kagent_core::remote::Refusal;
use rcgen::{ExtendedKeyUsagePurpose, KeyPair, PublicKeyData};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::version::TLS13;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::authority::Authority;
use crate::door::{Door, Paired};
use crate::identity::{look, params, DEVICE_CA};
use crate::serve::{Gateway, Timing};
use crate::test_rig::{ask, client, free_port, until_port, Daemon, Phone, Rig, DAEMON_PORT};

type Stream = tokio_rustls::client::TlsStream<TcpStream>;

pub const ID: &str = "d_1a2b3c4d";
pub const OTHER: &str = "d_00000002";
const HEALTH: &str = "GET /gateway/health HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n";

/// A device authority of its own, in a folder that is gone when this returns.
fn authority() -> Authority {
    let rig = Rig::new(json!({"mode": "lan", "address": "127.0.0.1"}));
    let ready = rig.prepare().unwrap();
    Arc::into_inner(ready.authority).unwrap()
}

fn public(key: &KeyPair) -> String {
    URL_SAFE_NO_PAD.encode(key.subject_public_key_info())
}

pub fn list(devices: &[(&str, &str)], revoked: &[&str]) -> DeviceList {
    DeviceList { devices: devices.iter().map(|(id, key)| DeviceKey { id: id.to_string(), tls_key: key.to_string() }).collect(), revoked: revoked.iter().map(|r| r.to_string()).collect() }
}

#[test]
fn every_condition_of_the_door() {
    let (ours, theirs) = (authority(), authority());
    let door = Paired::new(&ours.cert).unwrap();
    let key = public(&KeyPair::generate().unwrap());
    let stranger = public(&KeyPair::generate().unwrap());
    let now = Utc::now();
    let cert = ours.certify(ID, &key, now).unwrap();
    let paired = list(&[(ID, &key)], &[]);
    let lets_in = |cert: &CertificateDer<'_>, more: &[CertificateDer<'_>], list: &DeviceList| {
        let (_keep, devices) = watch::channel(list.clone());
        door.verifier(devices).verify_client_cert(cert, more, UnixTime::now()).is_ok()
    };
    assert!(lets_in(&cert, &[], &paired));
    assert_eq!(door.who(&cert, &paired).as_deref(), Some(ID));

    let of_time = |at: DateTime<Utc>| ours.certify(ID, &key, at).unwrap();
    for (what, cert, list) in [
        ("another authority", theirs.certify(ID, &key, now).unwrap(), &paired),
        ("a certificate that has ended", of_time(now - TimeDelta::days(4000)), &paired),
        ("one that has not begun", of_time(now + TimeDelta::days(2)), &paired),
        ("an empty list", cert.clone(), &DeviceList::default()),
        ("a device that is revoked", cert.clone(), &list(&[(ID, &key)], &[ID])),
        ("another key under this id", cert.clone(), &list(&[(ID, &stranger)], &[])),
        ("this key under another id", cert.clone(), &list(&[(OTHER, &key)], &[])),
        ("the id of one and the key of another", cert.clone(), &list(&[(ID, &stranger), (OTHER, &key)], &[])),
        ("the authority itself", ours.cert.clone(), &paired),
        ("no certificate at all", CertificateDer::from(b"junk".to_vec()), &paired),
        ("a name that is no id", ours.certify("d_1a2b3c4d ", &key, now).unwrap(), &paired),
    ] {
        assert!(!lets_in(&cert, &[], list), "{what}");
    }
    assert!(!lets_in(&cert, std::slice::from_ref(&ours.cert), &paired), "a chain");
}

#[test]
fn a_certificate_for_another_use_or_with_two_names_is_no_phones() {
    let rig = Rig::new(json!({"mode": "lan", "address": "127.0.0.1"}));
    let ready = rig.prepare().unwrap();
    let folder = crate::files::Folder { path: rig.gateway(), uid: crate::start::effective_uid() };
    let (ca, _) = look(&folder, &DEVICE_CA, Utc::now()).unwrap().settle(&folder, Utc::now()).unwrap();
    let door = Paired::new(&ready.authority.cert).unwrap();
    let key = KeyPair::generate().unwrap();
    let paired = list(&[(ID, &public(&key))], &[]);
    let make = |change: fn(&mut rcgen::CertificateParams)| {
        let mut p = params(ID, Utc::now());
        p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];
        change(&mut p);
        let issuer = rcgen::Issuer::new(params(DEVICE_CA.common_name, Utc::now()), &ca);
        p.signed_by(&key, &issuer).unwrap().der().clone()
    };
    let lets_in = |cert: CertificateDer<'static>| {
        let (_keep, devices) = watch::channel(paired.clone());
        door.verifier(devices).verify_client_cert(&cert, &[], UnixTime::now()).is_ok()
    };
    assert!(lets_in(make(|_| {})), "the same authority, made by hand");
    assert!(!lets_in(make(|p| p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth])));
    assert!(!lets_in(make(|p| p.extended_key_usages.clear())));
    assert!(!lets_in(make(|p| p.distinguished_name.push(rcgen::DnType::OrganizationName, "x"))));
}

pub struct Running {
    pub port: u16,
    pin: String,
    pub daemon: Arc<Daemon>,
    authority: Arc<Authority>,
    task: JoinHandle<Refusal>,
    _rig: Rig,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn up() -> Running {
    up_before(DAEMON_PORT).await
}

/// A Gateway that forwards to `daemon_port`.
pub async fn up_before(daemon_port: u16) -> Running {
    let port = free_port();
    let rig = Rig::new(json!({"mode": "lan", "address": "127.0.0.1", "port": port}));
    let ready = rig.prepare().unwrap();
    let (pin, authority, daemon) = (ready.identity.fingerprint.clone(), ready.authority.clone(), Daemon::standing());
    let door = Arc::new(Paired::new(&authority.cert).unwrap());
    let g = Gateway { ready, daemon_port, control: daemon.clone(), door, timing: Timing::default(), counts: Arc::default(), offer: Arc::default() };
    let r = Running { port, pin, daemon, authority, task: tokio::spawn(async move { g.run().await }), _rig: rig };
    until_port(r.port, true).await;
    r
}

impl Running {
    /// A phone with this Gateway's certificate, and its public key.
    pub fn phone(&self, id: &str) -> (Phone, String) {
        let mut info = String::new();
        let phone = Phone::with(|key| {
            info = public(key);
            self.authority.certify(id, &info, Utc::now()).unwrap()
        });
        (phone, info)
    }

    async fn health(&self, phone: &Phone) -> bool {
        ask(self.port, client(&self.pin, Some(phone), &TLS13), HEALTH).await.contains(r#"{"ok":true}"#)
    }

    pub async fn open(&self, phone: &Phone) -> Stream {
        let tcp = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).await.unwrap();
        let config = client(&self.pin, Some(phone), &TLS13);
        tokio_rustls::TlsConnector::from(Arc::new(config)).connect(ServerName::try_from("gateway.test").unwrap(), tcp).await.unwrap()
    }

    /// A connection that stays open after its first answer.
    async fn stay(&self, phone: &Phone) -> Stream {
        let mut tls = self.open(phone).await;
        tls.write_all(b"GET /gateway/health HTTP/1.1\r\nHost: x\r\n\r\n").await.unwrap();
        let mut seen = Vec::new();
        while !seen.ends_with(br#"{"ok":true}"#) {
            let mut buf = [0u8; 512];
            let n = tls.read(&mut buf).await.unwrap();
            assert!(n > 0, "closed: {}", String::from_utf8_lossy(&seen));
            seen.extend_from_slice(&buf[..n]);
        }
        tls
    }
}

pub async fn closes(tls: &mut Stream) -> bool {
    let end = tokio::time::timeout(Duration::from_secs(5), tls.read(&mut [0u8; 64])).await;
    matches!(end, Ok(Ok(0) | Err(_)))
}

#[tokio::test]
async fn exactly_the_paired_devices_get_in() {
    let r = up().await;
    let ((phone, key), (other, other_key)) = (r.phone(ID), r.phone(OTHER));
    assert!(!r.health(&phone).await, "nobody is on the list yet");
    r.daemon.list(list(&[(ID, &key)], &[]));
    assert!(r.health(&phone).await && !r.health(&other).await);
    r.daemon.list(list(&[(ID, &key), (OTHER, &other_key)], &[ID]));
    assert!(!r.health(&phone).await && r.health(&other).await, "revoked, and the other added");
    let elsewhere = up().await;
    elsewhere.daemon.list(list(&[(ID, &key), (OTHER, &other_key)], &[]));
    assert!(!elsewhere.health(&phone).await, "the certificate of another Gateway");
}

#[tokio::test]
async fn a_device_that_is_removed_or_dropped_loses_its_connections_at_once() {
    let r = up().await;
    let ((phone, key), (other, other_key)) = (r.phone(ID), r.phone(OTHER));
    r.daemon.list(list(&[(ID, &key), (OTHER, &other_key)], &[]));
    let (mut a, mut b, mut c) = (r.stay(&phone).await, r.stay(&phone).await, r.stay(&other).await);
    let ToDaemon::RemoteSession { device, state: SessionState::Opened, .. } = r.daemon.said().await else { panic!("no session") };
    assert_eq!(device, ID);
    let ToDaemon::RemoteSession { device, state: SessionState::Opened, .. } = r.daemon.said().await else { panic!("one session for two connections") };
    assert_eq!(device, OTHER);

    r.daemon.order(ToGateway::Drop { device: ID.into() });
    assert!(closes(&mut a).await && closes(&mut b).await);
    let ToDaemon::RemoteSession { device, state: SessionState::Closed, requests: 2, .. } = r.daemon.said().await else { panic!("the session goes on") };
    assert_eq!(device, ID);
    assert_eq!(r.daemon.said().await, ToDaemon::Dropped { device: ID.into(), connections: 2 });

    r.daemon.list(list(&[(ID, &key)], &[]));
    assert!(closes(&mut c).await, "removed from the list");
    assert!(!r.health(&other).await && r.health(&phone).await);
}
