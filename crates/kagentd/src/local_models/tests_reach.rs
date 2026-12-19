//! Every caller that turns a model or a provider into an address goes through `ProviderStore::reach` (local-models.md section 13.5):
//! the walk reads the production source of the daemon and of the provider crate and finds each file that reads a provider's address or
//! key, or calls a helper that dials one. Such a file reaches KAgent's router first, or it is on the list below with the reason it never
//! dials KAgent's router. A new caller that skips it fails here.

use std::path::{Path, PathBuf};

/// What reads a provider's address or key, or dials with them.
const MARKERS: [&str; 6] = [".api.base_url", "api_base(", "embeddings::embed(", "fetch_models(", ".api_key", "ask_cloud("];

/// What proves a file reaches KAgent's router (or refuses an unreached one) before it dials.
const REACHES: [&str; 4] = [".reach(", "reach_provider(", "reach_entry(", "ensure_reached("];

/// Files that read an address or a key but never dial KAgent's router, each with the reason.
const NEVER_DIALS: [(&str, &str); 20] = [
    ("kagentd/src/bots/voice.rs", "Gemini models only (a Gemini host and key)"),
    ("kagentd/src/live/session.rs", "Gemini Live only: it needs a key in the address, and KAgent's router stores none"),
    ("kagentd/src/local_models/mod.rs", "Ollama's address for the Ollama routes"),
    ("kagentd/src/project_rules/view.rs", "shows the address on the page, dials nothing"),
    ("kagentd/src/secrets.rs", "moves keys to and from the keyring, dials nothing"),
    ("kagentd/src/usage/quota.rs", "asks only a provider with a key (KAgent's router stores none)"),
    ("kagent-providers/src/caching.rs", "reads the host to decide prompt caching"),
    ("kagent-providers/src/config.rs", "reads the host to decide the auth header"),
    ("kagent-providers/src/local.rs", "decides whether a provider is local"),
    ("kagent-providers/src/routing.rs", "builds paths from an address it is given"),
    ("kagent-providers/src/project_rule.rs", "names the address in a refusal"),
    ("kagent-providers/src/router.rs", "the reach itself and the router helpers, given a reached address"),
    ("kagent-providers/src/store.rs", "the store: load, add, resolve"),
    ("kagent-providers/src/store/credentials.rs", "the store's keys"),
    ("kagent-providers/src/store/migrate.rs", "the store's migration"),
    ("kagent-providers/src/store/patch.rs", "the store's patch checks"),
    ("kagent-providers/src/store/resolve.rs", "the store's resolve"),
    ("kagent-providers/src/store/router.rs", "the store's side of the router: the placeholder and the reach"),
    ("kagent-providers/src/store/view.rs", "the provider view, dials nothing"),
    ("kagent-providers/src/usage/quota/mod.rs", "asks only a provider with a key (KAgent's router stores none)"),
];

fn crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if p.is_dir() {
            if name != "tests" && name != "fixtures" {
                walk(&p, out);
            }
        } else if name.ends_with(".rs") && !name.contains("test") && !name.contains("fake") && !name.contains("gated") {
            out.push(p);
        }
    }
}

/// The production part of a file: before its test module.
fn production(text: &str) -> &str {
    let mut from = 0;
    while let Some(i) = text[from..].find("#[cfg(test)]") {
        let at = from + i;
        let next = text[at + "#[cfg(test)]".len()..].trim_start();
        let line = next.lines().next().unwrap_or("");
        // `#[cfg(test)] mod tests;` declares a file elsewhere: the code after it is still production.
        let declared = line.trim_end().ends_with(';');
        if (next.starts_with("mod ") || next.starts_with("pub(crate) mod ") || next.starts_with("#[path")) && !declared {
            return &text[..at];
        }
        from = at + 1;
    }
    text
}

/// Whether production code reads an address or a key and does not reach first.
fn skips_reach(code: &str) -> bool {
    MARKERS.iter().any(|m| code.contains(m)) && !REACHES.iter().any(|r| code.contains(r))
}

#[test]
fn every_caller_that_dials_a_provider_reaches_kagents_router_first() {
    let root = crates();
    let mut files = Vec::new();
    walk(&root.join("kagentd/src"), &mut files);
    walk(&root.join("kagent-providers/src"), &mut files);
    let mut skipping = Vec::new();
    let mut dialers = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(&root).unwrap().display().to_string();
        let text = std::fs::read_to_string(f).unwrap();
        let code = production(&text);
        if !MARKERS.iter().any(|m| code.contains(m)) {
            continue;
        }
        if REACHES.iter().any(|r| code.contains(r)) {
            dialers.push(rel);
        } else if !NEVER_DIALS.iter().any(|(p, _)| *p == rel) {
            skipping.push(rel);
        }
    }
    assert!(skipping.is_empty(), "these read a provider's address or key without ProviderStore::reach: {skipping:#?}");
    dialers.sort();
    for must in ["kagent-providers/src/client.rs", "kagent-providers/src/discovery.rs", "kagent-providers/src/embeddings.rs", "kagentd/src/api/providers.rs", "kagentd/src/markets/model.rs", "kagentd/src/media/image.rs", "kagentd/src/memory/embedder.rs", "kagentd/src/screen.rs", "kagentd/src/screen_watch/env.rs", "kagentd/src/screen_watch/vision.rs"] {
        assert!(dialers.iter().any(|d| d == must), "{must} reaches: {dialers:#?}");
    }
    // A listed file that no longer reads an address is taken off the list.
    for (p, why) in NEVER_DIALS {
        let text = std::fs::read_to_string(root.join(p)).unwrap_or_else(|_| panic!("{p} ({why}) is gone: take it off the list"));
        assert!(MARKERS.iter().any(|m| production(&text).contains(m)), "{p} reads no address any more: take it off the list");
    }
}

#[test]
fn the_walk_sees_a_new_caller_that_skips_the_reach() {
    assert!(skips_reach("let url = format!(\"{}/chat\", r.provider.api.base_url);"));
    assert!(!skips_reach("let _f = store.reach(&mut r).await?; let url = r.provider.api.base_url;"));
    assert!(!skips_reach("fn f() {}"));
}
