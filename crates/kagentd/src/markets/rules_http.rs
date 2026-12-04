//! The routes of the owner's rules (markets.md section 13.8). Every handler is one call into `Markets`, which the tests drive. These routes are in the
//! owner's table of `server.rs`, so an agent token is refused by them; the `market` tool reads rules and never writes one.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use super::rules::{self, Condition, Rule, RulesFile};
use super::Markets;
use crate::server::{bad_request, not_found, ApiResult};
use crate::AppState;

/// The fields of a rule as the owner sends them. `id` and `enabled` are accepted and ignored: a rule is created off, and `enabled` has its own call.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuleInput {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub ticker: String,
    pub condition: Option<Condition>,
    #[serde(default)]
    pub value: f64,
    #[serde(default)]
    pub days: u32,
    pub cooldown_hours: Option<u32>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub id: Option<String>,
}

impl RuleInput {
    pub fn into_rule(self, id: &str) -> Result<Rule, String> {
        let condition = self.condition.ok_or_else(|| format!("condition: one of {}", rules::ALL.iter().map(|c| c.name()).collect::<Vec<_>>().join(", ")))?;
        Ok(Rule { id: id.into(), name: self.name.trim().into(), ticker: self.ticker.trim().trim_start_matches('$').to_uppercase(), condition, value: self.value, days: self.days, cooldown_hours: self.cooldown_hours.unwrap_or(24), enabled: false })
    }
}

impl Markets {
    pub(crate) fn tickers(&self) -> Vec<String> {
        self.watchlist().assets.into_iter().map(|a| a.ticker).collect()
    }

    /// One rule as the page and the tool show it: its fields, its words, its state, and the reading now (or why there is none).
    pub fn rule_json(&self, r: &Rule) -> Value {
        let st = self.rule_state(&r.id);
        let now = match self.read_rule(r) {
            Ok(x) => json!({"text": x.text, "fired": x.fired}),
            Err(why) => json!({"text": null, "why": why}),
        };
        let mut v = serde_json::to_value(r).unwrap_or(Value::Null);
        v["words"] = json!(r.words());
        v["text"] = json!(r.text());
        v["state"] = json!({"armed": st.armed, "lastFired": (st.last_fired > 0).then_some(st.last_fired), "fired": st.fired, "lastEval": st.last_eval, "note": st.note});
        v["now"] = now;
        v
    }

    /// `GET /api/markets/rules`.
    pub fn rules_json(&self) -> Value {
        json!({"rules": self.rules().iter().map(|r| self.rule_json(r)).collect::<Vec<_>>(),
               "conditions": rules::ALL.iter().map(|c| json!({"name": c.name(), "days": c.days_range()})).collect::<Vec<_>>(),
               "limits": {"rules": rules::MAX_RULES, "perAsset": rules::MAX_PER_ASSET}})
    }

    fn save_rules(&self, file: &RulesFile) -> Result<(), String> {
        rules::save(&self.config_dir, file)
    }

    /// `POST /api/markets/rules`: created off.
    pub fn create_rule(&self, input: RuleInput) -> Result<Value, String> {
        let mut file = rules::load(&self.config_dir);
        let ignored = input.enabled == Some(true);
        let rule = input.into_rule(&rules::next_id(&file.rules))?;
        rule.check(&self.tickers())?;
        rules::room(&file.rules, &rule, None)?;
        file.rules.push(rule.clone());
        self.save_rules(&file)?;
        let mut out = self.rule_json(&rule);
        out["notes"] = json!(if ignored { vec!["created off: a rule is switched on after it is saved, with its own switch"] } else { vec!["created off: backtest it, then switch it on"] });
        Ok(out)
    }

    /// `PUT /api/markets/rules/{id}`: replaces the fields; the rule is off again and its state starts over.
    pub fn update_rule(&self, id: &str, input: RuleInput) -> Result<Value, String> {
        let mut file = rules::load(&self.config_dir);
        let at = file.rules.iter().position(|r| r.id == id).ok_or_else(|| format!("no rule {id}"))?;
        let rule = input.into_rule(id)?;
        rule.check(&self.tickers())?;
        rules::room(&file.rules, &rule, Some(id))?;
        file.rules[at] = rule.clone();
        self.save_rules(&file)?;
        let _ = self.store.del_meta(&format!("rule:{id}"));
        let mut out = self.rule_json(&rule);
        out["notes"] = json!(["changed rules are off: switch it on again after the backtest"]);
        Ok(out)
    }

    /// `PUT /api/markets/rules/{id}/enabled {enabled}`. Switching on does not fire a rule that is already true: it waits to be armed.
    pub fn set_rule_enabled(&self, id: &str, enabled: bool) -> Result<Value, String> {
        let mut file = rules::load(&self.config_dir);
        let rule = file.rules.iter_mut().find(|r| r.id == id).ok_or_else(|| format!("no rule {id}"))?;
        rule.enabled = enabled;
        let rule = rule.clone();
        self.save_rules(&file)?;
        let mut st = self.rule_state(id);
        if enabled {
            st.armed = !self.read_rule(&rule).is_ok_and(|r| r.fired);
            self.save_rule_state(id, &st);
        }
        Ok(self.rule_json(&rule))
    }

    /// The rule a backtest is asked about: a stored one by id, or an ad-hoc one from fields or from the text form. Nothing is saved.
    pub fn rule_to_try(&self, id: Option<&str>, fields: Option<Value>, text: Option<&str>) -> Result<Rule, String> {
        let rule = match (id, fields, text) {
            (Some(id), _, _) => self.rules().into_iter().find(|r| r.id == id).ok_or_else(|| format!("no rule {id}"))?,
            (None, Some(f), _) => {
                let mut r = input(f)?.into_rule("")?;
                if r.name.is_empty() {
                    r.name = "draft".into();
                }
                r
            }
            (None, None, Some(t)) => Rule::parse_text(t)?,
            _ => return Err("give ruleId, rule {fields} or text".into()),
        };
        rule.check(&self.tickers())?;
        Ok(rule)
    }

    /// `POST /api/markets/rules/backtest {ruleId | rule | text}`.
    pub fn backtest_json(&self, body: &Value) -> Result<Value, String> {
        let rule = self.rule_to_try(body.get("ruleId").and_then(Value::as_str), body.get("rule").cloned(), body.get("text").and_then(Value::as_str))?;
        let b = self.backtest_rule(&rule)?;
        let mut v = b.json();
        v["name"] = json!(rule.name);
        v["text"] = json!(super::context::backtest_text(&b, &rule.name));
        Ok(v)
    }

    /// `DELETE /api/markets/rules/{id}`.
    pub fn delete_rule(&self, id: &str) -> Result<(), String> {
        let mut file = rules::load(&self.config_dir);
        let before = file.rules.len();
        file.rules.retain(|r| r.id != id);
        if file.rules.len() == before {
            return Err(format!("no rule {id}"));
        }
        self.save_rules(&file)?;
        let _ = self.store.del_meta(&format!("rule:{id}"));
        Ok(())
    }
}

fn input(body: Value) -> Result<RuleInput, String> {
    serde_json::from_value(body).map_err(|e| format!("the rule is {{name, ticker, condition, value, days, cooldownHours}}: {e}"))
}

fn missing(why: String) -> crate::server::HttpError {
    if why.starts_with("no rule ") { not_found(why) } else { bad_request(why) }
}

pub async fn get(State(st): State<Arc<AppState>>) -> Json<Value> {
    Json(st.markets.rules_json())
}

pub async fn post(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<(StatusCode, Json<Value>)> {
    let i = input(body).map_err(bad_request)?;
    st.markets.create_rule(i).map(|v| (StatusCode::CREATED, Json(v))).map_err(bad_request)
}

pub async fn put(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    let i = input(body).map_err(bad_request)?;
    st.markets.update_rule(&id, i).map(Json).map_err(missing)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Enabled {
    pub enabled: bool,
}

pub async fn put_enabled(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Enabled>) -> ApiResult<Json<Value>> {
    st.markets.set_rule_enabled(&id, body.enabled).map(Json).map_err(missing)
}

pub async fn delete(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    st.markets.delete_rule(&id).map(|()| StatusCode::NO_CONTENT).map_err(missing)
}

/// `POST /api/markets/rules/backtest`: the owner's click; it reads the store and saves nothing.
pub async fn backtest(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    st.markets.backtest_json(&body).map(Json).map_err(missing)
}
