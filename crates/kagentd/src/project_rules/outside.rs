//! A project's rule over the models that are reached outside a turn's request (routes.md section 12.12.3): the media tools, the live
//! voice model and the speech providers of pipeline voice. Each is decided by the rule of the conversation's folder, fails closed when
//! the rules cannot be read, and changes nothing for a conversation with no project or a project without a rule.

use std::sync::RwLock;

use kagent_core::session::SessionStore;
use kagent_providers::project_rule::{rule_words, RuleMode};
use kagent_providers::voice::catalog;
use kagent_providers::voice::Kind;
use kagent_providers::{is_local_url, split_account, ProviderStore};

use crate::sections::VoiceEngine;
use crate::settings::Settings;

/// The folder of session `id`, else of its nearest parent that has one (at most `MAX_PARENTS` up). `Err` when a record on the way
/// cannot be read: what cannot be told is treated as ruled (`untold`). No session (a call from a page) has no folder.
pub async fn session_project(store: &SessionStore, id: &str) -> Result<Option<String>, ()> {
    if id.is_empty() || id.starts_with("agent:") {
        return Ok(None);
    }
    let mut id = id.to_string();
    for _ in 0..=kagent_core::agent::MAX_PARENTS {
        let meta = store.meta(&id).await.map_err(|_| ())?;
        if let Some(project) = meta.project.filter(|p| !p.trim().is_empty()) {
            return Ok(Some(project));
        }
        match meta.parent {
            Some(parent) if parent != id => id = parent,
            _ => return Ok(None),
        }
    }
    Err(())
}

/// The sentence for a conversation whose record cannot be read, while any project has a rule (or the rules cannot be read).
pub fn untold(settings: &RwLock<Settings>, verb: &str) -> Option<String> {
    let ruled = super::ruled_folders(&settings.read().unwrap()).map(|f| !f.is_empty()).unwrap_or(true);
    ruled.then(|| format!("{verb}: the project of this conversation cannot be told (its record cannot be read), so it is treated as under a rule"))
}

/// Why `model_ref` may not receive the content of `project`. Unlike `project_refusal`, a ref that does not resolve is refused under a
/// rule that restricts: what cannot be told is not sent.
pub fn model_refusal(providers: &ProviderStore, project: &str, model_ref: &str) -> Option<String> {
    match providers.resolve(model_ref) {
        Ok(resolved) => providers.refusal_of(project, &resolved),
        Err(_) if providers.restricts(project) => Some(match providers.rule_for(project) {
            Ok(Some(a)) => format!("not sent: project {} {}; the model {model_ref} cannot be told", a.name(), rule_words(&a, providers)),
            _ => "not sent: the project rules cannot be read; nothing of a project is sent until they can".into(),
        }),
        Err(_) => None,
    }
}

/// The name and address of speech provider `id` for `kind`: its catalog address, else the one typed in Settings -> Voice -> Speech.
fn speech_place(settings: &RwLock<Settings>, id: &str, kind: Kind) -> (String, String) {
    let v = settings.read().unwrap().voice_config();
    let typed = if kind == Kind::Stt { v.stt_url } else { v.tts_url };
    match catalog::find(id) {
        Some(e) => (e.name.clone(), e.base.clone().unwrap_or(typed)),
        None => (id.to_string(), typed),
    }
}

/// Why speech provider `id` may not receive the content of `project` (routes.md section 12.12.3): it is not in the provider store, so
/// under `localOnly` its address decides and under `allow` its id. `verb`: "not sent" or "not started".
pub fn speech_refusal(settings: &RwLock<Settings>, providers: &ProviderStore, project: &str, id: &str, kind: Kind, verb: &str) -> Option<String> {
    let applied = match providers.rule_for(project) {
        Ok(Some(a)) if a.restricts() => a,
        Ok(_) => return None,
        Err(e) => return Some(format!("{verb}: the project rules cannot be read ({e}); nothing of a project is sent until they can")),
    };
    let (name, base) = speech_place(settings, id, kind);
    let allowed = match applied.rule.mode {
        RuleMode::Any => true,
        RuleMode::LocalOnly => is_local_url(&base),
        RuleMode::Allow => applied.rule.providers.iter().any(|p| split_account(p).0 == id),
    };
    let what = if kind == Kind::Stt { "speech to text" } else { "text to speech" };
    (!allowed).then(|| format!("{verb}: project {} {}; {what} is at {name} ({})", applied.name(), rule_words(&applied, providers), base.trim_end_matches('/')))
}

/// Why a voice session of `session` may not start or connect (routes.md section 12.12.3): the live model, or for pipeline voice its
/// speech providers. `None`: it may (no project, no rule, or the rule allows them).
pub async fn voice_refusal(settings: &RwLock<Settings>, providers: &ProviderStore, store: &SessionStore, session: &str) -> Option<String> {
    let project = match session_project(store, session).await {
        Ok(project) => project?,
        Err(()) => return untold(settings, "not started"),
    };
    if !providers.restricts(&project) {
        return None;
    }
    let (engine, live, stt, tts) = {
        let s = settings.read().unwrap();
        let v = s.voice_config();
        (v.engine, s.live_model.clone(), v.stt_provider, v.tts_provider)
    };
    if engine == VoiceEngine::Pipeline {
        return [(stt, Kind::Stt), (tts, Kind::Tts)].into_iter().filter(|(id, _)| !id.is_empty()).find_map(|(id, kind)| speech_refusal(settings, providers, &project, &id, kind, "not started"));
    }
    if live.trim().is_empty() {
        return None;
    }
    model_refusal(providers, &project, &live).map(|why| why.replacen("not sent", "not started", 1))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, RwLock};

    use serde_json::json;

    use super::*;

    #[tokio::test]
    async fn a_voice_session_of_a_ruled_project_does_not_start_at_a_model_or_speech_provider_the_rule_does_not_allow() {
        let dir = tempfile::tempdir().unwrap();
        let acme = std::fs::canonicalize(dir.path()).unwrap().display().to_string();
        let providers = ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap();
        providers.add_from_template("custom", Some("Far".into()), Some("https://remote.test/v1".into()), Some("k".into()), Default::default(), None).unwrap();
        providers.update("custom", |p| p.models.push(super::super::tests::row("live"))).unwrap();
        let mut s = Settings::defaults();
        s.patch(json!({"liveModel": "custom::live", "projectRules": {"rules": {&acme: {"mode": "localOnly"}}}})).unwrap();
        let settings = Arc::new(RwLock::new(s));
        super::super::install(&providers, settings.clone());
        let store = SessionStore::new(dir.path().join("sessions")).unwrap();
        let ruled = store.create("a").await.unwrap();
        let mut meta = ruled.clone();
        meta.project = Some(acme.clone());
        store.save_meta(&meta).await.unwrap();
        let free = store.create("b").await.unwrap().id;
        // The live model is remote: not started, naming the rule.
        let why = voice_refusal(&settings, &providers, &store, &ruled.id).await.expect("refused");
        assert!(why.starts_with("not started: project") && why.contains("allows only local providers; live is at Far"), "{why}");
        assert_eq!(voice_refusal(&settings, &providers, &store, &free).await, None, "no project: as before");
        // A live model that cannot be told is refused too.
        settings.write().unwrap().patch(json!({"liveModel": "nowhere::x"})).unwrap();
        assert!(voice_refusal(&settings, &providers, &store, &ruled.id).await.unwrap().contains("cannot be told"));
        // Pipeline voice: a speech provider at a remote address is refused, one on this machine is not.
        settings.write().unwrap().patch(json!({"voice": {"engine": "pipeline", "sttProvider": "groq", "sttModel": "whisper-large-v3"}})).unwrap();
        let why = voice_refusal(&settings, &providers, &store, &ruled.id).await.expect("refused");
        assert!(why.contains("speech to text"), "{why}");
        settings.write().unwrap().patch(json!({"voice": {"sttProvider": "local", "sttUrl": "http://127.0.0.1:8880/v1"}})).unwrap();
        assert_eq!(voice_refusal(&settings, &providers, &store, &ruled.id).await, None);
        // The rule set to any: nothing changes.
        settings.write().unwrap().patch(json!({"voice": {"sttProvider": "groq"}, "projectRules": {"rules": {&acme: {"mode": "any"}}}})).unwrap();
        assert_eq!(voice_refusal(&settings, &providers, &store, &ruled.id).await, None);
    }

    #[tokio::test]
    async fn a_voice_session_whose_record_or_parents_cannot_be_read_is_ruled() {
        let dir = tempfile::tempdir().unwrap();
        let acme = std::fs::canonicalize(dir.path()).unwrap().display().to_string();
        let providers = ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap();
        providers.add_from_template("custom", Some("Far".into()), Some("https://remote.test/v1".into()), Some("k".into()), Default::default(), None).unwrap();
        providers.update("custom", |p| p.models.push(super::super::tests::row("live"))).unwrap();
        let mut s = Settings::defaults();
        s.patch(json!({"liveModel": "custom::live", "projectRules": {"rules": {&acme: {"mode": "localOnly"}}}})).unwrap();
        let settings = Arc::new(RwLock::new(s));
        super::super::install(&providers, settings.clone());
        let store = SessionStore::new(dir.path().join("sessions")).unwrap();
        let orphan = store.create_with("o", kagent_core::session::SessionOrigin::Subagent, Some("gone".into())).await.unwrap().id;
        assert!(voice_refusal(&settings, &providers, &store, &orphan).await.is_some(), "a parent that cannot be read");
        let top = store.create("a").await.unwrap();
        let mut meta = top.clone();
        meta.project = Some(acme.clone());
        store.save_meta(&meta).await.unwrap();
        let kid = store.create_with("k", kagent_core::session::SessionOrigin::Subagent, Some(top.id.clone())).await.unwrap().id;
        let grandkid = store.create_with("g", kagent_core::session::SessionOrigin::Subagent, Some(kid)).await.unwrap().id;
        assert!(voice_refusal(&settings, &providers, &store, &grandkid).await.is_some(), "the grandparent's project");
        // No rule anywhere: a record that cannot be read changes nothing.
        settings.write().unwrap().patch(json!({"projectRules": {"rules": {&acme: null}}})).unwrap();
        assert_eq!(voice_refusal(&settings, &providers, &store, &orphan).await, None);
    }
}
