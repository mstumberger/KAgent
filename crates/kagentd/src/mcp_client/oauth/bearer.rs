//! The tokens in use (mcp-client.md section 9.8): the token a request carries, renewed before it expires and once on a `401`, one renewal
//! at a time per server, a rotated refresh token kept in the same write, a refused renewal that ends the sign-in ("sign in again"), and
//! Sign out.

use std::sync::{Arc, Weak};

use async_trait::async_trait;
use tokio::sync::Mutex as AsyncMutex;

use super::token_call::{self, TokenError};
use super::{mark, Record};
use crate::mcp_client::http_wire::Bearer;
use crate::mcp_client::{Mcp, State};

/// A token renewed this close to its expiry (seconds).
pub const MARGIN: i64 = 60;

/// The token source of one server's wire. It holds the module weakly: the module holds the wire.
pub struct ServerBearer {
    mcp: Weak<Mcp>,
    name: String,
}

fn gone() -> String {
    "KAgent is stopping".into()
}

#[async_trait]
impl Bearer for ServerBearer {
    async fn token(&self) -> Result<String, String> {
        self.mcp.upgrade().ok_or_else(gone)?.oauth_token(&self.name).await
    }
    async fn renew(&self, used: &str) -> Result<String, String> {
        self.mcp.upgrade().ok_or_else(gone)?.oauth_renew(&self.name, used).await
    }
    async fn rejected(&self) -> String {
        match self.mcp.upgrade() {
            Some(m) => m.oauth_end(&self.name, "sign in again: the server refused the renewed token").await,
            None => gone(),
        }
    }
}

impl Mcp {
    pub(crate) fn bearer_of(self: &Arc<Self>, name: &str) -> Arc<dyn Bearer> {
        Arc::new(ServerBearer { mcp: Arc::downgrade(self), name: name.to_string() })
    }

    fn renew_lock(&self, name: &str) -> Arc<AsyncMutex<()>> {
        self.oauth.renewing.lock().unwrap().entry(name.to_string()).or_default().clone()
    }

    /// The access token to send now; one that expires within the margin is renewed first.
    pub async fn oauth_token(&self, name: &str) -> Result<String, String> {
        let lock = self.renew_lock(name);
        let _one = lock.lock().await;
        let r = self.oauth.read(name).await?;
        let Some(t) = r.tokens.clone() else {
            return Err(mark(if r.again { "sign in again" } else { "the server asks you to sign in" }));
        };
        if t.expires_at.is_some_and(|e| e <= chrono::Utc::now().timestamp() + MARGIN) {
            return self.renew_locked(name, &r).await;
        }
        Ok(t.access)
    }

    /// The server refused `used`: renew, unless another request renewed it meanwhile (then that token).
    pub async fn oauth_renew(&self, name: &str, used: &str) -> Result<String, String> {
        let lock = self.renew_lock(name);
        let _one = lock.lock().await;
        let r = self.oauth.read(name).await?;
        match &r.tokens {
            Some(t) if t.access != used => Ok(t.access.clone()),
            Some(_) => self.renew_locked(name, &r).await,
            None => Err(mark(if r.again { "sign in again" } else { "the server asks you to sign in" })),
        }
    }

    /// The refresh, with the renewal lock held. A new refresh token replaces the old one in the same write; none keeps the old one.
    async fn renew_locked(&self, name: &str, r: &Record) -> Result<String, String> {
        let (Some(meta), Some(client), Some(tokens)) = (&r.meta, &r.client, &r.tokens) else { return Err(mark("the server asks you to sign in")) };
        let Some(refresh) = tokens.refresh.clone() else {
            return Err(self.oauth_end_locked(name, "sign in again: the token expired and the sign-in gave no refresh token").await);
        };
        let local = self.oauth_local(name, r, &meta.token_endpoint);
        match token_call::refresh(&self.oauth_net(), meta, local, client, &refresh).await {
            Ok(mut new) => {
                if new.refresh.is_none() {
                    new.refresh = Some(refresh);
                }
                let access = new.access.clone();
                self.oauth.update(name, |rec| rec.tokens = Some(new)).await?;
                Ok(access)
            }
            Err(TokenError::Refused(why)) => Err(self.oauth_end_locked(name, &format!("sign in again: {why}")).await),
            Err(TokenError::Unreachable(why)) => Err(format!("the token could not be renewed: {why}")),
        }
    }

    /// The sign-in is over: the tokens go, the server shows "sign in again". The marked reason, for the fault.
    pub(crate) async fn oauth_end(&self, name: &str, why: &str) -> String {
        let lock = self.renew_lock(name);
        let _one = lock.lock().await;
        self.oauth_end_locked(name, why).await
    }

    async fn oauth_end_locked(&self, name: &str, why: &str) -> String {
        if let Err(e) = self
            .oauth
            .update(name, |r| {
                r.tokens = None;
                r.again = true;
            })
            .await
        {
            tracing::warn!("the tokens of {name} were not forgotten: {e}");
        }
        mark(why)
    }

    /// Sign out: the refresh token (else the access token) is revoked when the metadata names where, then the tokens and a registered
    /// client are deleted; the owner's yes and a client he typed stay. The server waits for a sign-in.
    pub async fn oauth_logout(&self, name: &str) -> Result<(), String> {
        self.oauth_entry(name)?;
        self.oauth_cancel(name);
        let lock = self.renew_lock(name);
        let _one = lock.lock().await;
        let r = self.oauth.read(name).await?;
        if let (Some(meta), Some(client), Some(tokens)) = (&r.meta, &r.client, &r.tokens) {
            if let Some(endpoint) = &meta.revocation_endpoint {
                let local = self.oauth_local(name, &r, endpoint);
                let token = tokens.refresh.as_deref().unwrap_or(&tokens.access);
                if let Err(e) = token_call::revoke(&self.oauth_net(), meta, local, client, token).await {
                    tracing::warn!("the sign-out of {name} was not told to its sign-in server: {}", self.redact(&e));
                }
            }
        }
        self.oauth
            .update(name, |r| {
                r.tokens = None;
                r.again = false;
                if r.client.as_ref().is_some_and(|c| !c.by_hand) {
                    r.client = None;
                }
            })
            .await?;
        self.stop(name, State::SignIn("signed out".into())).await;
        Ok(())
    }
}
