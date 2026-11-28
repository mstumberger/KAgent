//! The references of a stored v2 setup follow the OpenCode providers that became one.

use serde_json::json;

use kagent_providers::ProviderStore;

use super::*;

fn migrated(dir: &tempfile::TempDir) -> (ProviderStore, Migrated) {
    let row = |id: &str| json!({"id": id, "name": "", "enabled": true, "roles": ["chat"], "smart": true, "config": {}});
    let p = |id: &str, models: &[&str]| json!({"id": id, "name": id, "templateId": id, "enabled": true, "apiKey": "k", "api": {"type": "openai-chat-completions", "baseUrl": "https://opencode.ai/zen/v1", "headers": {}}, "models": models.iter().map(|m| row(m)).collect::<Vec<_>>()});
    let file = json!({"schemaVersion": 2, "order": ["opencode-zen-chat", "opencode-go-chat"], "providers": {"opencode-zen-chat": p("opencode-zen-chat", &["kimi-k3", "big-pickle"]), "opencode-go-chat": p("opencode-go-chat", &["glm-5.3"])}});
    std::fs::write(dir.path().join("providers.json"), serde_json::to_vec(&file).unwrap()).unwrap();
    let s = ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap();
    let m = s.migrate().unwrap();
    (s, m)
}

#[test]
fn settings_and_profiles_follow_and_what_cannot_be_mapped_is_kept_and_told() {
    let dir = tempfile::tempdir().unwrap();
    let (store, m) = migrated(&dir);
    let file = store.providers();
    let path = dir.path().join("settings.json");
    let mut s = Settings::defaults();
    s.chat_model = "opencode-zen-chat::kimi-k3".into();
    s.fast_model = "opencode-go-chat::glm-5.3".into();
    s.fallback_model = "opencode-zen-chat::removed-long-ago".into();
    s.extra.insert("visionModel".into(), json!("opencode-zen-chat::big-pickle"));
    s.extra.insert("compaction".into(), json!({"fastModel": "opencode-go-chat::glm-5.3", "note": "opencode-zen-chat is a word here"}));
    let untouched = "gemini::gemini-3.8-flash";
    s.live_model = untouched.into();
    let log = settings(&file, &m, &mut s, &path);
    assert_eq!((s.chat_model.as_str(), s.fast_model.as_str()), ("opencode::kimi-k3", "opencode-go::glm-5.3"));
    assert_eq!(s.fallback_model, "opencode-zen-chat::removed-long-ago", "kept, not deleted");
    assert_eq!(s.extra["visionModel"], "opencode::big-pickle");
    assert_eq!(s.extra["compaction"]["fastModel"], "opencode-go::glm-5.3");
    assert_eq!(s.extra["compaction"]["note"], "opencode-zen-chat is a word here", "only references");
    assert_eq!(s.live_model, untouched);
    let log = log.join("\n");
    assert!(log.contains("fallbackModel: opencode-zen-chat::removed-long-ago is kept"), "{log}");
    assert!(log.contains("chatModel: opencode-zen-chat::kimi-k3 is now opencode::kimi-k3"), "{log}");
    assert_eq!(Settings::load(&path).unwrap().chat_model, "opencode::kimi-k3", "saved");

    let agents = dir.path().join("agents");
    std::fs::create_dir_all(&agents).unwrap();
    std::fs::write(agents.join("a.md"), "---\nname: a\ndescription: d\nmodel: opencode-go-chat::glm-5.3\nmaxIterations: 5\n---\n").unwrap();
    std::fs::write(agents.join("b.md"), "---\nname: b\ndescription: d\nmodel: opencode-zen-chat::gone\n---\n").unwrap();
    std::fs::write(agents.join("c.md"), "---\nname: c\ndescription: d\nmodel:\n---\n").unwrap();
    let log = profiles(&file, &m, &agents).join("\n");
    assert_eq!(std::fs::read_to_string(agents.join("a.md")).unwrap(), "---\nname: a\ndescription: d\nmodel: opencode-go::glm-5.3\nmaxIterations: 5\n---\n");
    assert!(std::fs::read_to_string(agents.join("b.md")).unwrap().contains("model: opencode-zen-chat::gone"), "kept");
    assert!(log.contains("agents/b.md: opencode-zen-chat::gone is kept"), "{log}");
}

#[test]
fn nothing_moved_nothing_changes() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = migrated(&dir);
    let mut s = Settings::defaults();
    s.chat_model = "gemini::x".into();
    let before = s.clone();
    assert!(settings(&store.providers(), &Migrated::default(), &mut s, &dir.path().join("settings.json")).is_empty());
    assert_eq!(s, before);
}
