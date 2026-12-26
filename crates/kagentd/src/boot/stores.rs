//! Start-up phase 2: the token, the settings, the providers, the machine, the audit log, the skills and the alerts. Moved from main.rs `run()`.

use std::sync::Arc;

use tokio::sync::broadcast;

use kagent_core::protocol::AgentEvent;

use crate::{api, machine, paths, provider_migration, secrets, settings, skills, skills_sources, startup, watch, VERSION};

/// What the stores phase made and later phases read (the settings and the snapshot are handed on by value).
pub(super) struct Stores {
    pub(super) token: String,
    pub(super) providers: Arc<kagent_providers::ProviderStore>,
    pub(super) machine: serde_json::Value,
    pub(super) events: broadcast::Sender<AgentEvent>,
    pub(super) audit: Arc<kagent_core::audit::AuditLog>,
    pub(super) skill_sources: Arc<skills_sources::SourceStore>,
    pub(super) content_rules: Arc<kagent_core::content_rule::ContentRules>,
    pub(super) skills: Arc<skills::SkillHub>,
    pub(super) alerts: Arc<watch::AlertManager>,
}

pub(super) async fn open(paths: &paths::Paths) -> anyhow::Result<(Stores, settings::Settings, Arc<machine::MachineSnapshot>)> {
    // Token: 32 random bytes hex, 0600, printed once per start.
    let token = match std::fs::read_to_string(paths.token()) {
        Ok(t) if !t.trim().is_empty() => t.trim().to_string(),
        _ => {
            use rand::RngCore;
            let mut bytes = [0u8; 32];
            rand::rng().fill_bytes(&mut bytes);
            let t: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            use std::io::Write;
            use std::os::unix::fs::PermissionsExt;
            let mut f = std::fs::File::create(paths.token())?;
            writeln!(f, "{t}")?;
            f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
            t
        }
    };

    let mut settings = settings::Settings::load(&paths.settings())?;
    // Keep the systemd user unit in sync with settings.startup.autostart (user
    // level only; enabling never starts a second copy of this daemon). A daemon
    // started under KAGENT_HOME or from target/ leaves the owner's unit alone.
    startup::sync_at_start(settings.startup.autostart);
    let catalog = kagent_providers::ProviderStore::builtin_catalog()?;
    // A model the settings name keeps its roles when the rows of an old fetch are corrected (models.md section 3).
    let named: Vec<String> = api::named_models(&settings).into_iter().map(|(_, r)| r).collect();
    let providers = Arc::new(kagent_providers::ProviderStore::load(paths.providers(), catalog, &named)?);
    let keyring = secrets::attach(providers.clone()).await;
    tracing::info!("provider keys: {}", if keyring { "Secret Service (desktop keyring)" } else { "providers.json (0600)" });
    // Schema 3 (models.md section 15.1): the split OpenCode providers become one, now that the keys are in memory; the settings and the
    // profiles that named a model of an old one follow. The file is copied to providers.json.v2.bak first.
    match providers.migrate() {
        Ok(moved) if !moved.moved.is_empty() => {
            let file = providers.providers();
            let lines = provider_migration::settings(&file, &moved, &mut settings, &paths.settings()).into_iter().chain(provider_migration::profiles(&file, &moved, &paths.config.join("agents")));
            lines.for_each(|l| tracing::info!("opencode migration: {l}"));
        }
        Ok(_) => {}
        Err(e) => tracing::warn!("providers.json could not be migrated to version 3: {e:#}"),
    }

    let snapshot = machine::MachineSnapshot::system().await;
    let machine = snapshot.current();
    let (events, _) = broadcast::channel(1024);
    let audit = std::sync::Arc::new(kagent_core::audit::AuditLog::open(&paths.data.join("audit.jsonl"))?);
    audit.append_start(VERSION).ok();
    // One skills library for the prompt, `load_skill` and the skills API, rescanned between turns.
    let skill_sources = Arc::new(skills_sources::SourceStore::load(paths.config.join("skill-sources.json"), paths.data.join("skill-sources")).map_err(anyhow::Error::msg)?);
    // What a turn may receive of a project (routes.md section 12.11): one decision and one record of the turns' scopes, shared by
    // memory recall, the sessions tools, the skills and the tickets.
    let content_rules = Arc::new(kagent_core::content_rule::ContentRules::default());
    let skills = Arc::new(skills::SkillHub::new(&paths.skills_roots(), &settings.skills_config().disabled, events.clone(), paths.skill_usage()).with_sources(skill_sources.clone())
        .with_guard(content_rules.clone(), Arc::new(kagent_core::skills::SkillProjects::at(paths.config.join("skill-projects.json")))));
    let alerts = watch::AlertManager::new(paths.data.join("alerts.json"), events.clone(), Some(audit.clone()), std::env::var_os("KAGENT_NO_NOTIFY").is_none());
    if let Some(q) = settings.extra.get("watchers").and_then(|w| w.get("quietHours")).and_then(serde_json::Value::as_str) {
        alerts.set_quiet_hours(q);
    }
    Ok((Stores { token, providers, machine, events, audit, skill_sources, content_rules, skills, alerts }, settings, snapshot))
}
