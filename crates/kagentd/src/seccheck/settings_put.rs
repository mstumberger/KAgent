//! `PUT /api/settings` around the section of the security checks (security-checks.md sections 4 and 22.3 P9; security work): the record of
//! the switches first, then the change, its seal and what follows from it, as one piece of work that the end of the request does not cut.

use std::future::Future;
use std::sync::Arc;

use axum::http::StatusCode;
use kagent_core::audit::remote;
use serde_json::Value;

use super::settings::KEY;
use super::{revision, Refusal, SecCheck};
use crate::server::HttpError;

impl From<Refusal> for HttpError {
    fn from(r: Refusal) -> Self {
        Self(r.status(), r.code, r.message)
    }
}

/// The phone behind this was taken out: nothing of it begins any more.
pub fn still_here() -> Result<(), HttpError> {
    match remote::is_out(&remote::current()) {
        true => Err(HttpError(StatusCode::FORBIDDEN, "stopped", remote::REVOKED.into())),
        false => Ok(()),
    }
}

impl SecCheck {
    /// Runs `apply`, which changes the settings by `patch`. In a task of its own, because a phone that loses its connection, or is revoked,
    /// drops the request at any await: a section that is saved and not sealed would read as changed outside KAgent, and the logs of a
    /// server that was switched off would go on being read.
    pub async fn with_settings<T: Send + 'static>(self: &Arc<Self>, patch: &Value, apply: impl Future<Output = Result<T, HttpError>> + Send + 'static) -> Result<T, HttpError> {
        let (sec, mut patch) = (self.clone(), patch.clone());
        // `apply` compares it, under the lock of the save. The record is about the change alone.
        revision::take(&mut patch)?;
        let work = async move {
            still_here()?;
            // Section 4: the owner's change of the section is sealed, unless it had been changed outside before.
            let seals = patch.get(KEY).is_some() && !sec.changed_outside();
            let record = sec.switches_record(&patch);
            if let Some(record) = &record {
                sec.record_change(record.clone())?;
            }
            let after = apply.await.inspect_err(|e| {
                if let Some(record) = record {
                    sec.record_refused(record, e.1);
                }
            })?;
            if seals {
                sec.seal_current();
            }
            // A server that was switched off loses where its logs were read up to, at once.
            sec.signs_prune();
            Ok(after)
        };
        let done = tokio::spawn(remote::scope(remote::current(), work)).await;
        done.unwrap_or_else(|e| Err(HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("the settings change did not end: {e}"))))
    }
}
