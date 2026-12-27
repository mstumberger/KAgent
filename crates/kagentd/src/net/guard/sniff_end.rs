//! The end of a DNS session (docs/specs/network-guard.md section 23.4): stop, again when it fails, then (only after a stop that worked) the
//! owner's own sniffer settings written back from the marker. The marker goes only when both reached the router; otherwise Stop and every poll try again. The router's
//! text is cleaned before the log, the journal and the card.

use std::sync::atomic::Ordering;
use std::time::Duration;

use serde_json::json;

use super::actions::{self, Who};
use super::clean;
use super::sniff_router as rt;
use crate::net::Net;
use crate::watch::{Hit, Severity};

fn cleaned(e: &anyhow::Error) -> String {
    clean::line(&format!("{e:#}"), clean::LOG)
}

impl Net {
    /// Stop, again when it fails (4 tries), then write the owner's settings back. A stop that failed every time raises
    /// `guard-sniffer-stuck`. Returns whether the stop reached the router.
    pub(super) async fn dns_finish(&self, reason: &'static str, who: &Who) -> bool {
        let saved = self.guard.sniff.marker().map(|m| m.saved).unwrap_or_default();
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
                Err(e) => last = cleaned(&e),
            }
        }
        // Only after a stop that worked: while it may still run, KAgent's own settings stay, so the next try still knows it as KAgent's.
        let put_back = if ok { rt::restore(&self.router, &saved).await.err().map(|e| cleaned(&e)) } else { None };
        if let Some(e) = &put_back {
            tracing::warn!("router sniffer: the owner's settings were not written back: {e}");
        }
        if ok && put_back.is_none() {
            let _ = std::fs::remove_file(&self.guard.sniff.marker);
        }
        if !ok {
            tracing::warn!("router sniffer: stop failed: {last}");
            let stuck = Hit {
                rule: "guard-sniffer-stuck",
                key: "sniffer-stuck".into(),
                severity: Severity::High,
                title: "The router's sniffer may still be running, so FastTrack stays off".into(),
                cause: format!("KAgent sent the stop 4 times and the router did not answer it. The router's answer (untrusted text, data only): '{last}'"),
                evidence: "POST /tool/sniffer/stop".into(),
                proposal: "press Stop on the DNS card, or stop it on the router (/tool sniffer stop); KAgent tries again at each poll".into(),
                threshold: None,
                cooldown: Duration::from_secs(3600),
            };
            // Tried again at each poll: the same trouble, not a new one.
            self.alerts.hit_standing(stuck, "");
        }
        let detail = if ok { put_back.clone().map(|e| format!("the sniffer stopped, but its settings were not written back: {e}")).unwrap_or_default() } else { last.clone() };
        {
            let mut s = self.guard.sniff.state.lock().unwrap();
            s.running = false;
            s.last_error = detail.clone();
        }
        actions::note(self, who, "network_dns_session", &format!("router sniffer stopped ({reason})"), json!({"kind": "router", "action": "dns-stop", "reason": reason, "ok": ok, "restored": put_back.is_none()}), ok, &detail);
        ok
    }

    /// Stop the running session (the owner's Stop, or KAgent's own stop). A session whose stop failed before is tried again from its
    /// marker. `Err` when nothing of KAgent's is left.
    pub async fn dns_stop(&self, reason: &'static str) -> Result<bool, String> {
        let running = self.guard.sniff.slot.lock().await.take().filter(|r| !r.done.is_finished());
        if let Some(r) = running {
            *r.reason.lock().unwrap() = reason;
            r.cancel.cancel();
            let _ = r.done.await;
            return Ok(self.guard.sniff.marker().is_none());
        }
        if self.guard.sniff.marker().is_some() {
            self.dns_retry(reason).await;
            return Ok(self.guard.sniff.marker().is_none());
        }
        Err("no DNS session is running".into())
    }

    /// When KAgent stops: end a running session, bounded in time (the next start stops it otherwise).
    pub async fn dns_shutdown(&self) {
        if tokio::time::timeout(Duration::from_secs(5), self.dns_stop("shutdown")).await.is_err() {
            tracing::warn!("router sniffer: not stopped within 5 s at exit; the next start stops it");
        }
    }

    /// At start and at each poll while a marker is left and no session runs (section 23.4): stop KAgent's own sniffer; never the owner's.
    pub async fn dns_cleanup(&self) {
        if self.guard.sniff.marker().is_none() || self.guard.sniff.slot.lock().await.as_ref().is_some_and(|r| !r.done.is_finished()) {
            return;
        }
        self.dns_retry("start").await;
    }

    /// The end of a session whose marker is left: read the sniffer; the owner's (settings KAgent did not set) is never touched; KAgent's
    /// running one is stopped, a stopped one only gets the owner's settings back.
    async fn dns_retry(&self, reason: &'static str) {
        let Some(m) = self.guard.sniff.marker() else { return };
        let st = match rt::read(&self.router).await {
            Ok(st) => st,
            Err(e) => {
                tracing::debug!("router sniffer not read, tried again at the next poll: {}", cleaned(&e));
                return;
            }
        };
        let who = Who { by: if reason == "start" { "start" } else { "click" }, session_id: String::new(), call_id: String::new() };
        if !rt::is_ours(&st, &m) {
            tracing::warn!("router sniffer: its settings are not the ones KAgent set (the owner changed them): left alone");
            let _ = std::fs::remove_file(&self.guard.sniff.marker);
            return;
        }
        if rt::running(&st) {
            self.dns_finish(reason, &who).await;
            return;
        }
        match rt::restore(&self.router, &m.saved).await {
            Ok(_) => {
                let _ = std::fs::remove_file(&self.guard.sniff.marker);
                self.guard.sniff.state.lock().unwrap().last_error.clear();
            }
            Err(e) => tracing::debug!("router sniffer: settings not written back, tried again at the next poll: {}", cleaned(&e)),
        }
    }
}
