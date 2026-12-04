//! The calls to the token endpoint (mcp-client.md sections 9.7 and 9.8): the code for tokens, the refresh, and the revocation of Sign out.
//! Every form carries `resource` (facts: in the token request). No error names a token, a code or a verifier: only the server's `error`
//! code, cut to one line.

use reqwest::{Method, Url};
use serde_json::Value;

use super::fetch::{json_object, text, Body, Net};
use super::{ClientReg, Meta, Tokens};
use crate::mcp_client::untrusted;

#[derive(Debug, Clone, PartialEq)]
pub enum TokenError {
    /// The sign-in server refused (an `error` answer, or a bad token answer): the sign-in is over.
    Refused(String),
    /// It could not be asked (no answer, `5xx`): the tokens stay.
    Unreachable(String),
}

impl TokenError {
    pub fn text(&self) -> &str {
        match self {
            Self::Refused(t) | Self::Unreachable(t) => t,
        }
    }
}

/// The longest a token is taken to live without an `expires_in`.
const MAX_LIFE: i64 = 365 * 24 * 3600;

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// The tokens of a `2xx` answer (RFC 6749 section 5.1, not read today): `access_token`, `token_type` Bearer, `expires_in`, `refresh_token`.
fn tokens_of(status: u16, a: &super::fetch::Answer) -> Result<Tokens, TokenError> {
    let m = json_object(a, "token answer").map_err(|e| if status >= 500 { TokenError::Unreachable(format!("the sign-in server answered HTTP {status}")) } else { TokenError::Refused(e) })?;
    if !(200..300).contains(&status) {
        let code = text(&m, "error", 200).map(|e| untrusted::line(&e, 60)).unwrap_or_else(|| "no reason".into());
        return Err(if status >= 500 { TokenError::Unreachable(format!("the sign-in server answered HTTP {status}")) } else { TokenError::Refused(format!("the sign-in server refused: {code} (HTTP {status})")) });
    }
    let access = text(&m, "access_token", 16 * 1024).ok_or_else(|| TokenError::Refused("the sign-in server's answer has no access token".into()))?;
    let kind = m.get("token_type").and_then(Value::as_str).unwrap_or("");
    if !kind.eq_ignore_ascii_case("bearer") {
        return Err(TokenError::Refused(format!("the sign-in server gave a token of type \"{}\", not Bearer", untrusted::line(kind, 30))));
    }
    let expires_at = m.get("expires_in").and_then(Value::as_i64).filter(|e| *e >= 0).map(|e| now() + e.min(MAX_LIFE));
    Ok(Tokens { access, refresh: text(&m, "refresh_token", 16 * 1024), expires_at })
}

async fn call(net: &Net, meta: &Meta, local: bool, client: &ClientReg, mut form: Vec<(&'static str, String)>) -> Result<Tokens, TokenError> {
    let url = Url::parse(&meta.token_endpoint).map_err(|_| TokenError::Refused("the token endpoint is not an address".into()))?;
    form.push(("client_id", client.id.clone()));
    form.push(("resource", meta.resource.clone()));
    if let Some(secret) = &client.secret {
        form.push(("client_secret", secret.clone()));
    }
    let a = net.send(Method::POST, &url, local, &[("accept", "application/json")], Body::Form(form)).await.map_err(|e| TokenError::Unreachable(e.text))?;
    tokens_of(a.status, &a)
}

/// The code of the redirect for tokens.
pub async fn exchange(net: &Net, meta: &Meta, local: bool, client: &ClientReg, code: &str, verifier: &str, redirect: &str) -> Result<Tokens, TokenError> {
    let form = vec![("grant_type", "authorization_code".to_string()), ("code", code.to_string()), ("redirect_uri", redirect.to_string()), ("code_verifier", verifier.to_string())];
    call(net, meta, local, client, form).await
}

/// New tokens for a refresh token. An answer without a refresh token keeps the old one (the caller's rule).
pub async fn refresh(net: &Net, meta: &Meta, local: bool, client: &ClientReg, refresh_token: &str) -> Result<Tokens, TokenError> {
    call(net, meta, local, client, vec![("grant_type", "refresh_token".to_string()), ("refresh_token", refresh_token.to_string())]).await
}

/// Sign out at the server when it names a revocation endpoint (RFC 7009, not read today). Its answer is not needed.
pub async fn revoke(net: &Net, meta: &Meta, local: bool, client: &ClientReg, token: &str) -> Result<(), String> {
    let Some(raw) = &meta.revocation_endpoint else { return Ok(()) };
    let url = Url::parse(raw).map_err(|_| "the revocation endpoint is not an address".to_string())?;
    let form = vec![("token", token.to_string()), ("client_id", client.id.clone())];
    net.send(Method::POST, &url, local, &[], Body::Form(form)).await.map(|_| ()).map_err(|e| e.text)
}
