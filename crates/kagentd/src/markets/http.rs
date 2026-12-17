//! The routes of market watch (markets.md section 9). Every handler is one call into `Markets`, which the tests drive; the stock key is stored
//! like the Brave key (Secret Service, else a 0600 file) and never shown.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use super::feeds::{active, starter};
use super::types::{all_types, Urgency};
use super::watchlist::{self, Watchlist};
use super::{texts, Markets};
use crate::secrets::TokenStore;
use crate::server::{bad_request, not_found, ApiResult, HttpError};
use crate::AppState;

fn internal(e: anyhow::Error) -> HttpError {
    HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("{e:#}"))
}

impl Markets {
    fn key_store(&self) -> TokenStore {
        match self.key_file.get() {
            Some(path) => TokenStore::File(path.clone()),
            None => TokenStore::slot(&self.config_dir, super::KEY_SLOT),
        }
    }

    /// `GET /api/markets`: the state, the feeds with what happened to each, the price sources and their budgets.
    pub async fn view(&self) -> Value {
        let cfg = self.config();
        let now = self.clock.now();
        let mut feeds: Vec<Value> = Vec::new();
        for f in starter() {
            feeds.push(self.feed_json(&f.id, &f.name, &f.url, &f.kind, &f.note, !cfg.feeds.disabled.contains(&f.id), false));
        }
        for f in &cfg.feeds.custom {
            feeds.push(self.feed_json(&f.id, &f.name, &f.url, &f.kind, "your own feed", true, true));
        }
        let mut sources = Vec::new();
        for s in &self.sources {
            let st = self.source_status(s.name());
            let used = self.ledgers.lock().unwrap().get(s.name()).map(|l| l.used_today()).unwrap_or_default();
            sources.push(json!({"name": s.name(), "class": s.class().name(), "delayed": s.delayed(), "ready": s.ready().await, "failures": st.failures, "error": st.error,
                                "budget": {"perMin": s.budget().per_min, "perDay": s.budget().per_day}, "usedToday": used.1}));
        }
        json!({
            "enabled": cfg.enabled,
            "now": now,
            "quiet": self.quiet_at(&cfg, now),
            "feeds": feeds,
            "activeFeeds": active(&cfg).len(),
            "sources": sources,
            "stocksKey": {"configured": self.key_store().get().await.ok().flatten().is_some()},
            "events24h": self.store.events_since(now - 86_400, 1000).len(),
            "assets": self.watchlist().assets.len(),
            "types": all_types(),
            "model": {"local": cfg.local_model, "cloudHeadlines": cfg.cloud_headlines, "available": self.model.get().is_some()},
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn feed_json(&self, id: &str, name: &str, url: &str, kind: &str, note: &str, enabled: bool, custom: bool) -> Value {
        let s = self.store.feed_state(id);
        json!({"id": id, "name": name, "url": url, "kind": kind, "note": note, "enabled": enabled, "custom": custom,
               "lastFetch": s.last_fetch, "lastOk": s.last_ok, "failures": s.failures, "nextTry": s.next_try, "error": s.error, "items": s.items, "title": s.title})
    }

    /// `GET /api/markets/watchlist`.
    pub fn watchlist_json(&self) -> Value {
        json!({"assets": self.rows().iter().map(|r| r.json()).collect::<Vec<_>>()})
    }

    /// `PUT /api/markets/watchlist {assets}`.
    pub fn put_watchlist(&self, body: Value) -> Result<Value, String> {
        let list: Watchlist = serde_json::from_value(json!({"schemaVersion": 1, "assets": body.get("assets").cloned().unwrap_or(Value::Null)})).map_err(|e| format!("the assets are not a list of {{ticker, name, aliases, class}}: {e}"))?;
        watchlist::save(&self.config_dir, list)?;
        Ok(self.watchlist_json())
    }

    /// `GET /api/markets/events`: filtered by urgency, asset and type, newest first.
    pub fn events_json(&self, urgency: Option<&str>, asset: Option<&str>, kind: Option<&str>, limit: usize) -> Result<Value, String> {
        let want = match urgency.filter(|u| !u.is_empty()) {
            Some(u) => Some(Urgency::parse(u).ok_or("urgency: now, soon, digest or drop")?),
            None => None,
        };
        let asset = asset.map(|a| a.trim().to_uppercase()).filter(|a| !a.is_empty());
        let kind = kind.filter(|k| !k.is_empty());
        if let Some(k) = kind {
            if !all_types().contains(&k) && k != "price" && k != "rule" {
                return Err(format!("type: one of {}, or price or rule", all_types().join(", ")));
            }
        }
        let mut list = self.store.events_since(self.clock.now() - 30 * 86_400, 500);
        list.retain(|e| want.is_none_or(|w| e.urgency == w) && asset.as_ref().is_none_or(|a| e.assets.contains(a)) && kind.is_none_or(|k| e.kind == k || e.kinds().iter().any(|x| x == k)));
        list.truncate(limit.clamp(1, 200));
        Ok(json!({"events": list.iter().map(|e| { let mut v = serde_json::to_value(e).unwrap_or(Value::Null); v["sourceCount"] = json!(e.source_count()); v["details"] = json!(texts::details(e)); v }).collect::<Vec<_>>()}))
    }

    /// `POST /api/markets/feeds/test {url}`: one fetch through the egress guard, so the owner sees whether an address is a feed.
    pub async fn test_feed(&self, url: &str) -> Value {
        let url = url.trim();
        match self.reader.fetch(url, None, None).await {
            Ok(super::fetch::Outcome::Feed { feed, .. }) => json!({"ok": true, "title": feed.title, "items": feed.items.len(), "newest": feed.items.first().map(|i| i.title.clone()).unwrap_or_default()}),
            Ok(super::fetch::Outcome::NotModified) => json!({"ok": true, "title": "", "items": 0, "newest": ""}),
            Err(why) => json!({"ok": false, "error": why}),
        }
    }

    pub async fn put_key(&self, body: Value) -> ApiResult<Value> {
        let key = body.get("key").and_then(Value::as_str).map(str::trim).unwrap_or_default().to_string();
        crate::web::settings::check_key(&key).map_err(bad_request)?;
        self.key_store().set(&key).await.map_err(internal)?;
        Ok(json!({"configured": true}))
    }

    pub async fn clear_key(&self) -> ApiResult<()> {
        self.key_store().clear().await.map_err(internal)
    }
}

/// `GET /api/markets`.
pub async fn get(State(st): State<Arc<AppState>>) -> Json<Value> {
    Json(st.markets.view().await)
}

/// `GET /api/markets/watchlist`.
pub async fn get_watchlist(State(st): State<Arc<AppState>>) -> Json<Value> {
    Json(st.markets.watchlist_json())
}

/// `PUT /api/markets/watchlist {assets}`.
pub async fn put_watchlist(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    st.markets.put_watchlist(body).map(Json).map_err(bad_request)
}

#[derive(Deserialize)]
pub struct EventsQuery {
    pub urgency: Option<String>,
    pub asset: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub limit: Option<usize>,
}

/// `GET /api/markets/events?urgency=&asset=&type=&limit=`.
pub async fn get_events(State(st): State<Arc<AppState>>, Query(q): Query<EventsQuery>) -> ApiResult<Json<Value>> {
    st.markets.events_json(q.urgency.as_deref(), q.asset.as_deref(), q.kind.as_deref(), q.limit.unwrap_or(100)).map(Json).map_err(bad_request)
}

/// `POST /api/markets/events/{id}/mute`: the topics of the event, for 4 hours.
pub async fn mute(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    use super::port::MarketsPort;
    st.markets.mute(&id, 4).map(|text| Json(json!({"text": text}))).ok_or_else(|| not_found(format!("no event {id}")))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UrlBody {
    pub url: String,
}

/// `POST /api/markets/feeds/test {url}`.
pub async fn test_feed(State(st): State<Arc<AppState>>, Json(body): Json<UrlBody>) -> Json<Value> {
    Json(st.markets.test_feed(&body.url).await)
}

/// `PUT /api/markets/stocks-key {key}`.
pub async fn put_key(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    st.markets.put_key(body).await.map(Json)
}

/// `DELETE /api/markets/stocks-key`.
pub async fn delete_key(State(st): State<Arc<AppState>>) -> ApiResult<StatusCode> {
    st.markets.clear_key().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/markets/refresh`: a pass now (the 5 minute rule per feed and the budgets of the sources still hold).
pub async fn refresh(State(st): State<Arc<AppState>>) -> Json<Value> {
    if !st.markets.config().enabled {
        return Json(json!({"ran": false, "reason": "market watch is off"}));
    }
    let changed = st.markets.tick().await;
    Json(json!({"ran": true, "changed": changed.len()}))
}
