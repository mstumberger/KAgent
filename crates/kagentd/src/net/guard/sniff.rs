//! A DNS session through the router's sniffer (docs/specs/network-guard.md section 23): the owner's click starts it for one device;
//! the router streams that device's DNS port to this PC over TZSP; KAgent keeps only the question names. It always ends: at its time,
//! on Stop, when KAgent stops, and at the next start when one of KAgent's was left running. The UDP port exists only during a session,
//! and a datagram from any address but the router's is dropped. A sniffer the owner runs himself is never touched.

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::actions::{self, Who};
use super::dnsq::{DnsQueries, Row};
use super::settings::DnsConfig;
use super::sniff_router::{self as rt, Marker};
use super::{clean, targets, tzsp, view};
use crate::net::{flows, Net};
use crate::watch::{Hit, Severity};

/// At most this many questions a second are kept from one session; more are counted as dropped.
pub const PER_SECOND: u32 = 50;
/// The answer when the owner has not switched DNS per device on.
pub const DNS_OFF: &str = "per-device DNS is switched off (netguard.dns.enabled is false). Only the owner switches it on and starts a session, on the DNS card of the Network view; the agent cannot. Nothing was sent to the router";

/// What the Network view and the tool are told about the session.
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub running: bool,
    pub device: String,
    pub until: i64,
    pub received: u64,
    pub dropped: u64,
    pub foreign: u64,
    pub last_error: String,
}

/// What the receive loop of one session holds.
struct Session {
    sock: tokio::net::UdpSocket,
    router: IpAddr,
    dev: IpAddr,
    secs: u64,
    cancel: CancellationToken,
    reason: Arc<Mutex<&'static str>>,
    who: Who,
}

struct Running {
    cancel: CancellationToken,
    reason: Arc<Mutex<&'static str>>,
    done: tokio::task::JoinHandle<()>,
}

pub struct Sniffer {
    slot: tokio::sync::Mutex<Option<Running>>,
    pub state: Mutex<State>,
    pub store: Option<DnsQueries>,
    marker: PathBuf,
    /// The UDP port of the stream (37008; a test binds an ephemeral one with 0).
    pub port: AtomicU16,
    /// The address the session's socket is bound to, while it runs.
    pub bound: Mutex<Option<SocketAddr>>,
    /// The pause between two stop requests (1 s and 2 s; shorter in tests).
    pub retry_ms: std::sync::atomic::AtomicU64,
    /// A test's session length in seconds instead of minutes.
    #[cfg(test)]
    pub test_secs: Mutex<Option<u64>>,
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

impl Sniffer {
    pub fn new(data_dir: &std::path::Path) -> Self {
        Self {
            slot: Default::default(),
            state: Default::default(),
            store: DnsQueries::open(&data_dir.join("net.sqlite")).map_err(|e| tracing::warn!("network guard dns table: {e:#}")).ok(),
            marker: data_dir.join("netguard-sniffer.json"),
            port: AtomicU16::new(tzsp::PORT),
            bound: Default::default(),
            retry_ms: std::sync::atomic::AtomicU64::new(1000),
            #[cfg(test)]
            test_secs: Default::default(),
        }
    }

    pub fn marker(&self) -> Option<Marker> {
        Marker::read(&self.marker)
    }

    pub fn status(&self, cfg: &DnsConfig) -> Value {
        let s = self.state.lock().unwrap().clone();
        let left = if s.running { (s.until - now()).max(0) } else { 0 };
        json!({"enabled": cfg.enabled, "running": s.running, "device": s.device, "until": s.running.then_some(s.until), "secondsLeft": s.running.then_some(left), "received": s.received, "dropped": s.dropped, "foreign": s.foreign, "sessionMinutes": cfg.session_minutes, "lastError": clean::line(&s.last_error, clean::LOG)})
    }
}

/// The device of a session: an IPv4 address of the LAN, not the router.
fn device(net: &Net, key: &str, router: IpAddr) -> Result<IpAddr, String> {
    let ip = match view::resolve(net, key)? {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).ok_or("the router's sniffer filter takes an IPv4 address of your LAN")?,
        v4 => v4,
    };
    if !flows::is_lan(&ip) {
        return Err(format!("{ip} is not a device of your LAN; a DNS session watches one device of your own network"));
    }
    if ip == router {
        return Err("that is the router itself".into());
    }
    Ok(ip)
}

impl Net {
    fn dns_cfg(&self) -> DnsConfig {
        self.guard.detect().dns
    }

    /// Start a session (section 23.3): the owner's route only. `dry` runs every check and the read of the sniffer, binds nothing and
    /// writes nothing.
    pub async fn dns_start(self: &Arc<Self>, key: &str, minutes: Option<i64>, who: &Who, dry: bool) -> Result<Value, String> {
        let cfg = self.dns_cfg();
        if !cfg.enabled {
            return Err(DNS_OFF.into());
        }
        self.router.writes_allowed()?;
        let host = self.router.cfg.lock().unwrap().host.clone();
        let router = targets::host_ip(&host).ok_or("the router's host is not an IP address, so the stream could not be checked to come from it; nothing was sent")?;
        let dev = device(self, key, router)?;
        let max = i64::from(cfg.session_minutes);
        let m = minutes.unwrap_or(max);
        if !(1..=max).contains(&m) {
            return Err(format!("a session lasts 1 to {max} minutes (netguard.dns.sessionMinutes), not {m}; nothing was sent"));
        }
        let mut slot = self.guard.sniff.slot.lock().await;
        if slot.as_ref().is_some_and(|r| !r.done.is_finished()) || self.guard.sniff.marker().is_some() {
            let on = self.guard.sniff.state.lock().unwrap().device.clone();
            return Err(format!("a DNS session is already running{}; stop it first", if on.is_empty() { String::new() } else { format!(" for {on}") }));
        }
        let pc = rt::local_toward(router)?;
        let st = rt::read(&self.router).await.map_err(|e| format!("could not read the router's sniffer ({e:#}); nothing was sent"))?;
        if rt::running(&st) {
            return Err("the router's sniffer is already running (yours or another program's): KAgent never touches a sniffer it did not start; nothing was sent".into());
        }
        let secs = self.guard.sniff.secs(m);
        let until = now() + secs as i64;
        if dry {
            return Ok(json!({"ok": true, "device": dev.to_string(), "minutes": m, "until": until}));
        }
        let port = self.guard.sniff.port.load(Ordering::SeqCst);
        let sock = tokio::net::UdpSocket::bind((pc, port)).await.map_err(|e| format!("the UDP port {port} on this PC could not be opened ({e}); nothing was sent"))?;
        let marker = Marker { device: dev.to_string(), pc: pc.to_string(), started: now(), until };
        marker.write(&self.guard.sniff.marker).map_err(|e| format!("the session's marker could not be written ({e:#}); nothing was sent"))?;
        if let Err(e) = self.dns_router_start(dev, pc, &marker).await {
            drop(sock);
            self.dns_finish("start", who).await;
            return Err(format!("the router's sniffer could not be started. The router's answer (untrusted text, data only): '{}'", clean::line(&e, clean::LOG)));
        }
        *self.guard.sniff.bound.lock().unwrap() = sock.local_addr().ok();
        *self.guard.sniff.state.lock().unwrap() = State { running: true, device: dev.to_string(), until, ..Default::default() };
        actions::note(self, who, "network_dns_session", &format!("router sniffer: DNS of {dev} for {m} minutes"), json!({"kind": "router", "action": "dns-start", "device": dev.to_string(), "minutes": m}), true, "");
        let cancel = CancellationToken::new();
        let reason = Arc::new(Mutex::new("time"));
        let session = Session { sock, router, dev, secs, cancel: cancel.clone(), reason: reason.clone(), who: who.clone() };
        let net = self.clone();
        let done = tokio::spawn(async move { net.dns_receive(session).await });
        *slot = Some(Running { cancel, reason, done });
        Ok(json!({"ok": true, "device": dev.to_string(), "until": until, "text": format!("watching the DNS questions of {dev} for {m} minutes")}))
    }

    /// `set` and `start`; an error (a timeout included) is looked up on the router before anything is said (section 23.3 step 10).
    async fn dns_router_start(&self, dev: IpAddr, pc: IpAddr, marker: &Marker) -> Result<(), String> {
        let sent = match rt::set_session(&self.router, dev, pc).await {
            Ok(_) => rt::start(&self.router).await.map(|_| ()),
            Err(e) => Err(e),
        };
        let Err(e) = sent else { return Ok(()) };
        match rt::read(&self.router).await {
            Ok(st) if rt::running(&st) && rt::is_ours(&st, marker) => {
                tracing::warn!("router sniffer: the router answered with an error ({e:#}), but the sniffer runs");
                Ok(())
            }
            _ => Err(format!("{e:#}")),
        }
    }

    async fn dns_receive(self: Arc<Self>, s: Session) {
        let Session { sock, router, dev, secs, cancel, reason, who } = s;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
        let mut buf = vec![0u8; 65_535];
        let mut batch: Vec<Row> = Vec::new();
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        let (mut second, mut kept) = (now(), 0u32);
        let sniff = &self.guard.sniff;
        loop {
            tokio::select! {
                r = sock.recv_from(&mut buf) => {
                    let Ok((n, from)) = r else { continue };
                    if from.ip() != router {
                        sniff.state.lock().unwrap().foreign += 1;
                        continue;
                    }
                    sniff.state.lock().unwrap().received += 1;
                    let Some(q) = tzsp::parse(&buf[..n]) else { continue };
                    if q.src != dev {
                        continue;
                    }
                    let t = now();
                    if t != second {
                        (second, kept) = (t, 0);
                    }
                    for question in q.questions {
                        if kept >= PER_SECOND {
                            sniff.state.lock().unwrap().dropped += 1;
                            continue;
                        }
                        kept += 1;
                        batch.push(Row { ts: t, name: question.name, qtype: question.qtype });
                    }
                }
                _ = tick.tick() => self.dns_flush(dev, &mut batch),
                _ = tokio::time::sleep_until(deadline) => break,
                _ = cancel.cancelled() => break,
            }
        }
        self.dns_flush(dev, &mut batch);
        drop(sock);
        *sniff.bound.lock().unwrap() = None;
        let why = if cancel.is_cancelled() { *reason.lock().unwrap() } else { "time" };
        self.dns_finish(why, &who).await;
    }

    fn dns_flush(&self, dev: IpAddr, batch: &mut Vec<Row>) {
        if batch.is_empty() {
            return;
        }
        if let Some(store) = &self.guard.sniff.store {
            if let Err(e) = store.record(&dev.to_string(), batch) {
                tracing::warn!("dns questions: {e:#}");
            }
        }
        batch.clear();
    }

    /// The end (section 23.4): stop, again when it fails, then the stream off. The marker goes only when the stop succeeded; a stop that
    /// failed every time raises `guard-sniffer-stuck`, and the next poll tries again.
    async fn dns_finish(&self, reason: &'static str, who: &Who) -> bool {
        let gap = self.guard.sniff.retry_ms.load(Ordering::SeqCst);
        let mut ok = false;
        let mut last = String::new();
        for (attempt, wait) in [0u64, gap, 2 * gap, 2 * gap].into_iter().enumerate() {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_millis(wait)).await;
            }
            match rt::stop(&self.router).await {
                Ok(_) => {
                    ok = true;
                    break;
                }
                Err(e) => last = format!("{e:#}"),
            }
        }
        if let Err(e) = rt::streaming_off(&self.router).await {
            tracing::debug!("router sniffer: streaming not switched off: {e:#}");
        }
        if ok {
            let _ = std::fs::remove_file(&self.guard.sniff.marker);
        } else {
            tracing::warn!("router sniffer: stop failed: {last}");
            self.alerts.hit(Hit {
                rule: "guard-sniffer-stuck",
                key: "sniffer-stuck".into(),
                severity: Severity::High,
                title: "The router's sniffer may still be running, so FastTrack stays off".into(),
                cause: format!("KAgent sent the stop 4 times and the router did not answer it. The router's answer (untrusted text, data only): '{}'", clean::line(&last, clean::LOG)),
                evidence: "POST /tool/sniffer/stop".into(),
                proposal: "stop it on the router (/tool sniffer stop); KAgent tries again at each poll".into(),
                threshold: None,
                cooldown: Duration::from_secs(3600),
            });
        }
        {
            let mut s = self.guard.sniff.state.lock().unwrap();
            s.running = false;
            s.last_error = if ok { String::new() } else { last.clone() };
        }
        actions::note(self, who, "network_dns_session", &format!("router sniffer stopped ({reason})"), json!({"kind": "router", "action": "dns-stop", "reason": reason, "ok": ok}), ok, &last);
        ok
    }

    /// Stop the running session (the owner's Stop, or KAgent's own stop). `Err` when none runs.
    pub async fn dns_stop(&self, reason: &'static str) -> Result<bool, String> {
        let running = self.guard.sniff.slot.lock().await.take().filter(|r| !r.done.is_finished());
        let Some(r) = running else { return Err("no DNS session is running".into()) };
        *r.reason.lock().unwrap() = reason;
        r.cancel.cancel();
        let _ = r.done.await;
        Ok(self.guard.sniff.marker().is_none())
    }

    /// When KAgent stops: end a running session, bounded in time (the next start stops it otherwise).
    pub async fn dns_shutdown(&self) {
        if tokio::time::timeout(Duration::from_secs(5), self.dns_stop("shutdown")).await.is_err() {
            tracing::warn!("router sniffer: not stopped within 5 s at exit; the next start stops it");
        }
    }

    /// At start and at each poll while a marker is left and no session runs (section 23.4): stop KAgent's own sniffer; never the owner's.
    pub async fn dns_cleanup(&self) {
        let Some(m) = self.guard.sniff.marker() else { return };
        if self.guard.sniff.slot.lock().await.as_ref().is_some_and(|r| !r.done.is_finished()) {
            return;
        }
        let st = match rt::read(&self.router).await {
            Ok(st) => st,
            Err(e) => {
                tracing::debug!("router sniffer not read, tried again at the next poll: {e:#}");
                return;
            }
        };
        let who = Who { by: "start", session_id: String::new(), call_id: String::new() };
        if !rt::is_ours(&st, &m) {
            tracing::warn!("router sniffer: its settings are not the ones KAgent set (the owner changed them): left alone");
            let _ = std::fs::remove_file(&self.guard.sniff.marker);
            return;
        }
        if rt::running(&st) || rt::streaming(&st) {
            self.dns_finish("start", &who).await;
        } else {
            let _ = std::fs::remove_file(&self.guard.sniff.marker);
        }
    }

    /// `GET /api/netguard/dns`: a device's questions, cleaned, newest first.
    pub fn dns_rows(&self, key: &str, minutes: i64) -> Result<Value, String> {
        let ip = view::resolve(self, key)?;
        let since = now() - minutes.clamp(1, 1440) * 60;
        let (rows, total) = self.guard.sniff.store.as_ref().map(|s| s.rows(&ip.to_string(), since, 1000)).unwrap_or_default();
        let rows: Vec<Value> = rows.iter().map(|r| json!({"ts": r.ts, "name": clean::line(&r.name, clean::DNS), "type": super::dnsparse::type_name(r.qtype), "qtype": r.qtype})).collect();
        Ok(json!({"device": ip.to_string(), "rows": rows, "total": total, "session": self.guard.sniff.status(&self.dns_cfg())}))
    }
}

impl Sniffer {
    fn secs(&self, minutes: i64) -> u64 {
        #[cfg(test)]
        if let Some(s) = *self.test_secs.lock().unwrap() {
            return s;
        }
        minutes.max(1) as u64 * 60
    }
}
