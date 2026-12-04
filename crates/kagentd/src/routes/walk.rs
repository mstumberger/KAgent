//! The choice of the steps of a walk (routes.md section 3): the candidates of the Brain's ref and of the fallback, what each is now,
//! the order the providers' route source gives, and the states `GET /api/routes` shows.

use chrono::{DateTime, Local, Utc};
use kagent_core::agent::routes::{LimitSeen, Walk, WalkAsk};
use serde_json::{json, Value};

use super::settings::route_name;
use super::{step_of, RouteBook};

/// A model that may be asked, with how it is named to the owner.
#[derive(Debug, Clone)]
pub(super) struct Cand {
    pub concrete: String,
    /// An entry of a route: its provider must have a key (a plain model keeps the old rules).
    pub from_route: bool,
}

/// Why a candidate is not used now.
#[derive(Debug, Clone)]
pub(super) struct Why {
    /// `switched off`, `no key`, `out`, `kept for you`, `cooling`, `not allowed` (a project's provider rule).
    pub state: &'static str,
    pub text: String,
    pub until: Option<DateTime<Utc>>,
}

impl Why {
    /// A reason that comes from now and passes, not from a setting: the turn is refused with it when nothing else is left.
    fn dynamic(&self) -> bool {
        matches!(self.state, "out" | "kept for you" | "cooling")
    }
}

/// `09:00` of today, or `Nov 29 09:00` of another day, in the machine's time.
pub(crate) fn when(at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let (local, today) = (at.with_timezone(&Local), now.with_timezone(&Local));
    if local.date_naive() == today.date_naive() { local.format("%H:%M").to_string() } else { local.format("%b %-d %H:%M").to_string() }
}

impl RouteBook {
    /// The candidates of a model ref: the entries of a route, or the model itself.
    pub(super) fn expand(&self, model_ref: &str) -> Vec<Cand> {
        let Some(name) = route_name(model_ref) else {
            return if model_ref.trim().is_empty() { Vec::new() } else { vec![Cand { concrete: model_ref.to_string(), from_route: false }] };
        };
        let routing = self.settings.read().unwrap().routing_config();
        routing.routes.get(name).map(|r| r.entries.iter().map(|e| Cand { concrete: e.concrete(), from_route: true }).collect()).unwrap_or_default()
    }

    /// `model (Provider, credential)`: what the owner reads. Never a key.
    pub(super) fn label(&self, concrete: &str) -> String {
        let Some((part, model)) = kagent_providers::split_ref(concrete) else { return concrete.to_string() };
        let (pid, credential) = kagent_providers::split_account(part);
        let provider = self.providers.provider(pid).map_or_else(|| pid.to_string(), |p| p.name);
        let model = model.strip_prefix("models/").unwrap_or(model);
        match credential {
            Some(c) => format!("{model} ({provider}, {c})"),
            None => format!("{model} ({provider})"),
        }
    }

    /// Whether `cand` can be asked now, or why not.
    pub(super) fn verdict(&self, cand: &Cand, unattended: bool) -> Result<(), Why> {
        let off = |text: String| Why { state: "switched off", text, until: None };
        if let Some(reason) = self.providers.unusable(&cand.concrete) {
            return Err(off(reason.to_string()));
        }
        if cand.from_route && self.providers.resolve(&cand.concrete).is_ok_and(|r| !r.has_key()) {
            return Err(Why { state: "no key", text: "has no key".into(), until: None });
        }
        if let Some(why) = self.gated(cand, unattended) {
            return Err(why);
        }
        if let Some(until) = self.cooling_until(&cand.concrete) {
            return Err(Why { state: "cooling", text: format!("failed a moment ago and is left out until {}", when(until, self.now())), until: Some(until) });
        }
        Ok(())
    }

    /// The limits' say (U3): an entry that is out is not asked before its reset, and unattended work keeps the owner's reserve.
    fn gated(&self, cand: &Cand, unattended: bool) -> Option<Why> {
        let gate = self.gate.read().unwrap().clone()?;
        let (account, model) = kagent_providers::split_ref(&cand.concrete)?;
        gate.blocked(account, model, unattended, self.now()).map(|b| Why { state: b.state, text: b.text, until: b.until })
    }

    /// The walk of a turn (routes.md section 3) and the line the record keeps of it.
    pub(super) fn plan(&self, ask: &WalkAsk<'_>) -> (Walk, String, Option<LimitSeen>) {
        let mut cands = self.expand(ask.model_ref);
        for c in self.expand(ask.fallback_ref) {
            if !cands.iter().any(|o| o.concrete == c.concrete) {
                cands.push(c);
            }
        }
        let (mut ready, mut cooling, mut skipped) = (Vec::new(), Vec::new(), Vec::<(Cand, Why)>::new());
        // The project's provider rule (routes.md section 12.6) comes first: a refused entry is never asked, whatever else it is.
        let mut refused: Option<String> = None;
        for c in cands.iter() {
            if let Some(sentence) = ask.project.and_then(|p| self.providers.project_refusal(p, &c.concrete)) {
                let name = ask.project.and_then(|p| self.providers.rule_for(p).ok().flatten()).map_or_else(|| "this project".to_string(), |a| format!("project {}", a.name()));
                skipped.push((c.clone(), Why { state: "not allowed", text: format!("is not allowed by the provider rule of {name}"), until: None }));
                refused.get_or_insert(sentence);
                continue;
            }
            match self.verdict(c, ask.unattended) {
                Ok(()) => ready.push(c.clone()),
                Err(w) if w.state == "cooling" => cooling.push(c.clone()),
                Err(w) => skipped.push((c.clone(), w)),
            }
        }
        // A cooling entry is used only when nothing else can be (routes.md section 3, item 3).
        let chosen = if ready.is_empty() { &cooling } else { &ready };
        let steps: Vec<_> = chosen.iter().filter_map(|c| step_of(&self.providers, &c.concrete)).collect();
        let first_cand = cands.first().map(|c| c.concrete.clone());
        let mut why = format!("candidates: {}", cands.iter().map(|c| self.label(&c.concrete)).collect::<Vec<_>>().join(", "));
        for (c, w) in &skipped {
            why.push_str(&format!("; skipped {}: {}", self.label(&c.concrete), w.text));
        }
        if !ready.is_empty() && !cooling.is_empty() {
            why.push_str(&format!("; left out while cooling: {}", cooling.iter().map(|c| self.label(&c.concrete)).collect::<Vec<_>>().join(", ")));
        }
        let mut walk = Walk { steps, refuse: None, notice: None };
        let mut limit = None;
        match walk.steps.first() {
            // Nothing allowed is left: the turn ends with the rule's sentence before any request, never with a refused entry.
            None if refused.is_some() => walk.refuse = refused,
            None => {
                // Nothing can be asked: the reasons end the turn, when a limit or a cool-down is among them (a model that is only
                // switched off keeps the old behaviour, and the request fails with its own error).
                if skipped.iter().any(|(_, w)| w.dynamic()) || !cooling.is_empty() {
                    let all: Vec<String> = skipped.iter().map(|(c, w)| (c, w.text.clone())).chain(cooling.iter().map(|c| (c, "is cooling down".to_string()))).map(|(c, t)| format!("{} {t}", self.label(&c.concrete))).collect();
                    let which = route_name(ask.model_ref).map_or("the model".to_string(), |n| format!("route {n}"));
                    let text = format!("{which} has nothing to answer with now: {}", all.join("; "));
                    // A workflow parks a task on this (workflows.md section 13.1): the earliest reset, when each limit has one.
                    let limits: Vec<_> = skipped.iter().filter(|(_, w)| matches!(w.state, "out" | "kept for you")).collect();
                    if !limits.is_empty() && cooling.is_empty() && limits.len() == skipped.len() {
                        let until = if limits.iter().all(|(_, w)| w.until.is_some()) { limits.iter().filter_map(|(_, w)| w.until).min() } else { None };
                        limit = Some(LimitSeen { until, said: text.clone() });
                    }
                    walk.refuse = Some(text);
                }
            }
            Some(first) if first_cand.as_deref() != Some(first.model_ref.as_str()) => {
                // The first candidate was left out: one notice says which and why.
                let head = &cands[0];
                let left = skipped.iter().find(|(s, _)| s.concrete == head.concrete).map(|(_, w)| w.text.clone()).or_else(|| (cooling.iter().any(|s| s.concrete == head.concrete) && !ready.is_empty()).then(|| "failed a moment ago".to_string()));
                if let Some(text) = left {
                    let c = head;
                    walk.notice = Some(format!("{} {text} - answering with {}", self.label(&c.concrete), self.label(&first.model_ref)));
                }
            }
            Some(_) => {}
        }
        (walk, why, limit)
    }

    /// The refs of route `name`, ordered as a caller that is not in a turn should try them: the entries that can be asked now first, in
    /// the order written, then the others in the order written (so a route whose entries are all out still resolves).
    pub(super) fn order_now(&self, name: &str) -> Option<Vec<String>> {
        let routing = self.settings.read().unwrap().routing_config();
        let route = routing.routes.get(name)?;
        let cands: Vec<_> = route.entries.iter().map(|e| Cand { concrete: e.concrete(), from_route: true }).collect();
        let (ok, rest): (Vec<_>, Vec<_>) = cands.into_iter().partition(|c| self.verdict(c, false).is_ok());
        Some(ok.into_iter().chain(rest).map(|c| c.concrete).collect())
    }

    /// `GET /api/routes`: the routes with each entry's state now.
    pub fn view(&self) -> Value {
        let routing = self.settings.read().unwrap().routing_config();
        let routes: Vec<Value> = routing
            .routes
            .iter()
            .map(|(name, route)| {
                let entries: Vec<Value> = route
                    .entries
                    .iter()
                    .map(|e| {
                        let cand = Cand { concrete: e.concrete(), from_route: true };
                        let (state, why, until) = match self.verdict(&cand, false) {
                            Ok(()) => ("ready", String::new(), None),
                            Err(w) => (w.state, w.text, w.until),
                        };
                        let (provider, model) = e.model.split_once("::").unwrap_or((&e.model, ""));
                        json!({
                            "model": e.model, "credential": e.credential,
                            "providerName": self.providers.provider(provider).map(|p| p.name).unwrap_or_else(|| provider.to_string()),
                            "modelName": model.strip_prefix("models/").unwrap_or(model),
                            "state": state, "why": why, "until": until.map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
                        })
                    })
                    .collect();
                json!({"name": name, "job": route.job, "entries": entries, "ref": format!("route::{name}")})
            })
            .collect();
        json!({"routes": routes})
    }
}
