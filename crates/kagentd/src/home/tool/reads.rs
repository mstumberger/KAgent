//! The reads of `home` (home-assistant.md section 5): `list` and `state`. Every state read is remembered for the cards.

use serde_json::Value;

use super::super::card::ids_of;
use super::super::client::{entity_ok, HaError};
use super::super::table;
use super::super::text::{self, FENCE};
use super::{HomeTool, LIST_DEFAULT, LIST_MAX, STATE_MAX};

impl HomeTool {
    pub(super) async fn list(&self, input: &Value) -> Result<String, HaError> {
        let domain = input.get("domain").and_then(Value::as_str).map(str::trim).filter(|d| !d.is_empty());
        if let Some(d) = domain {
            if !d.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') {
                return Err(HaError::Invalid("domain is a word like light, switch or climate".into()));
            }
        }
        let name = input.get("name").and_then(Value::as_str).map(|n| n.trim().to_lowercase()).filter(|n| !n.is_empty());
        let limit = input.get("limit").and_then(Value::as_u64).map_or(LIST_DEFAULT, |n| (n as usize).clamp(1, LIST_MAX));
        let mut found: Vec<Value> = self
            .home
            .client()
            .await?
            .states()
            .await?
            .into_iter()
            .filter(|s| s["entity_id"].as_str().is_some_and(entity_ok))
            .filter(|s| domain.is_none_or(|d| table::domain_of(s["entity_id"].as_str().unwrap_or("")) == d))
            .filter(|s| name.as_deref().is_none_or(|n| text::name_of(s).to_lowercase().contains(n) || s["entity_id"].as_str().unwrap_or("").replace('_', " ").contains(n) || s["entity_id"].as_str().unwrap_or("").contains(n)))
            .collect();
        found.sort_by(|a, b| a["entity_id"].as_str().cmp(&b["entity_id"].as_str()));
        let total = found.len();
        let mut out = vec![FENCE.to_string(), format!("{total} entities{}{}; entity id | name | state | attributes:", domain.map(|d| format!(" in {d}")).unwrap_or_default(), name.as_deref().map(|n| format!(" matching '{}'", crate::net::guard::clean::line(n, 60))).unwrap_or_default())];
        for s in found.iter().take(limit) {
            self.remember_state(s);
            out.push(text::list_line(s, ""));
        }
        if total > limit {
            out.push(format!("{} more: narrow it with domain or name.", total - limit));
        }
        Ok(out.join("\n"))
    }

    pub(super) async fn state(&self, input: &Value) -> Result<String, HaError> {
        let ids = ids_of(input)?;
        if ids.len() > STATE_MAX {
            return Err(HaError::Invalid(format!("state reads at most {STATE_MAX} entities at once")));
        }
        let c = self.home.client().await?;
        let mut out = vec![FENCE.to_string()];
        for id in ids {
            match c.state(&id).await? {
                Some(s) => {
                    self.remember_state(&s);
                    out.push(text::full(&s, ""));
                }
                None => out.push(format!("{id}: Home Assistant has no such entity")),
            }
        }
        Ok(out.join("\n"))
    }
}
