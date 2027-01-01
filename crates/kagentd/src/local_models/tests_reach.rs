//! Every caller that turns a model or a provider into an address goes through `ProviderStore::reach` (local-models.md section 13.5):
//! the walk reads every file built into the daemon and the provider crate (found from the crate's root through its `mod` declarations,
//! so a test module is left out by its `#[cfg(test)]` and never by its name), and in it every function that reads a provider's address
//! or key, or calls a helper that returns or dials one. Such a function reaches KAgent's router itself, or it is on one of the lists
//! below with the reason it never dials KAgent's router. One function that reaches does not clear the others of its file. A new caller
//! that skips the reach fails here.

use std::path::{Path, PathBuf};

#[path = "tests_reach_src.rs"]
pub(crate) mod src;

use src::{functions, mask, production_files, strip_test, uses};

/// What reads a provider's address or key, or returns or dials one.
const MARKERS: [&str; 19] = [
    ".api.base_url",
    ".api_key",
    "api_base(",
    "models_url(",
    "embeddings_url(",
    "embeddings::url(",
    "embeddings::embed(",
    "decide_url(",
    "with_key(",
    "decide::decide(",
    "fetch_models(",
    "Auth::of(",
    "router::root_of(",
    "model_status(",
    "watch_loading(",
    "stream_url(",
    "chat_url(",
    "messages_url(",
    "ask_cloud(",
];

/// What proves a function reaches KAgent's router (or refuses an unreached one), or holds its live address, before it dials.
const REACHES: [&str; 6] = [".reach(", "reach_provider(", "reach_entry(", "ensure_reached(", "router_access(", "ensure_router("];

/// Files that read an address or a key but never dial KAgent's router, each with the reason.
const NEVER_DIALS: [(&str, &str); 27] = [
    ("kagentd/src/resources/read.rs", "what is held (resources.md): the owner's own routers and Ollama at this machine; a provider of KAgent's router is left out"),
    ("kagentd/src/resources/router.rs", "asks and unloads the owner's own router, given its address by read.rs, never KAgent's router"),
    ("kagentd/src/media/jobs/mod.rs", "video and music jobs run on Google Gemini's Interactions API only: any other provider is refused before a request"),
    ("kagentd/src/media/jobs/runner.rs", "ends a job at Gemini with the Gemini provider's key (KAgent's router stores none)"),
    ("kagentd/src/media/jobtool.rs", "plans and asks for a Gemini job: reads whether the address is local and whether a key is set, dials nothing"),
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
    ("kagent-providers/src/store/load.rs", "the store: load, add, resolve"),
    ("kagent-providers/src/store/order.rs", "the store: load, add, resolve"),
    ("kagent-providers/src/store/credentials.rs", "the store's keys"),
    ("kagent-providers/src/store/migrate.rs", "the store's migration"),
    ("kagent-providers/src/store/patch.rs", "the store's patch checks"),
    ("kagent-providers/src/store/resolve.rs", "the store's resolve"),
    ("kagent-providers/src/store/router.rs", "the store's side of the router: the placeholder and the reach"),
    ("kagent-providers/src/store/view.rs", "the provider view, dials nothing"),
    ("kagent-providers/src/usage/quota/mod.rs", "asks only a provider with a key (KAgent's router stores none)"),
];

/// Functions in other files that read an address or a key without reaching, each with the reason: they are given a model that their
/// caller reached, or they compare and dial nothing.
const GIVEN_REACHED: [(&str, &str, &str); 20] = [
    ("kagent-providers/src/server_facts.rs", "read_preset_windows", "reads /models of the address `window_of` passed through `ensure_reached`, never KAgent's router, only when it is this machine"),
    ("kagentd/src/training/teacher.rs", "lookup", "compares the address to decide whether the teacher is on this machine, dials nothing"),
    ("kagent-providers/src/client.rs", "start_limit", "reads the host of the model `stream` reached, to pick a time limit"),
    ("kagent-providers/src/client.rs", "is_local_ollama", "reads the host of the model `stream` reached, for keep_alive"),
    ("kagent-providers/src/client.rs", "endpoint", "the address of the model `stream` reached"),
    ("kagent-providers/src/client.rs", "request", "the key and headers of the model `stream` reached"),
    ("kagent-providers/src/client/router_turn.rs", "watch_loading", "watches the model the turn reached"),
    ("kagent-providers/src/server_facts.rs", "read_url", "reads /props of the address `complete_inner` reached (via `read`) or of a provider that is not KAgent's router (via `read_bare`, after `ensure_reached`), only when it is this machine (`is_this_machine`), with that provider's own key"),
    ("kagent-providers/src/client/facts.rs", "start_targets", "picks the providers read at start: never KAgent's router (its address is a placeholder until reached; a router is read after a request), only a loopback address; dials nothing"),
    ("kagent-providers/src/embeddings.rs", "url", "the address of the provider `embed` reached"),
    ("kagent-providers/src/embeddings.rs", "with_key", "the key and headers of the provider `embed` or `decide` reached"),
    ("kagent-providers/src/decide.rs", "server_message", "takes the key out of an error's text, dials nothing"),
    ("kagentd/src/api/providers/model_test.rs", "test_provider", "checks that an address is set; the request goes through ProvidersClient or the Decider, which reach"),
    ("kagentd/src/screen.rs", "cloud_vision_model", "picks a model with a key, and KAgent's router stores none"),
    ("kagentd/src/screen_watch/env.rs", "turn_busy", "compares addresses, dials nothing"),
    ("kagentd/src/screen_watch/vision.rs", "local_model", "a model of KAgent's router gets the unreached placeholder and is asked through look_router"),
    ("kagentd/src/local_models/migrate/plan.rs", "local_ollama_ids", "reads whether an Ollama provider's address is loopback to pick the providers a migration moves, dials nothing"),
    ("kagentd/src/local_models/migrate/preview_refs.rs", "fill", "reads whether an Ollama provider's address is loopback for the preview, dials nothing"),
    ("kagentd/src/local_models/runtime/yours.rs", "provider_at", "compares the address with the owner's own server's, to name the provider that has it; dials nothing"),
    ("kagentd/src/research/mod.rs", "models", "reads whether the address is this machine, to ask a local model one page at a time; the requests go through ProvidersClient, which reaches"),
];

fn crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

/// The functions of `src` that read an address or a key and do not reach, with what they read.
fn skipping(src: &str) -> Vec<(String, Vec<&'static str>)> {
    let code = strip_test(&mask(src));
    functions(&code)
        .into_iter()
        .filter_map(|(name, body)| {
            let read: Vec<&str> = MARKERS.iter().copied().filter(|m| uses(&body, m)).collect();
            (!read.is_empty() && !REACHES.iter().any(|r| uses(&body, r))).then_some((name, read))
        })
        .collect()
}

/// Whether some function of `src` reads an address and reaches.
fn reaches(src: &str) -> bool {
    functions(&strip_test(&mask(src))).iter().any(|(_, b)| MARKERS.iter().any(|m| uses(b, m)) && REACHES.iter().any(|r| uses(b, r)))
}

#[test]
fn every_caller_that_dials_a_provider_reaches_kagents_router_first() {
    let root = crates();
    let mut files = production_files(&root.join("kagentd/src/main.rs"));
    files.extend(production_files(&root.join("kagent-providers/src/lib.rs")));
    assert!(files.len() > 500 && files.iter().any(|f| f.ends_with("kagentd/src/markets/backtest.rs")), "the walk follows the modules: {}", files.len());
    assert!(!files.iter().any(|f| f.ends_with("local_models/tests_router.rs") || f.ends_with("local_models/fake_router.rs")), "test modules are left out");
    let (mut bad, mut dialers, mut given) = (Vec::new(), Vec::new(), Vec::new());
    for f in &files {
        let rel = f.strip_prefix(&root).unwrap().display().to_string();
        let src = std::fs::read_to_string(f).unwrap();
        if reaches(&src) {
            dialers.push(rel.clone());
        }
        if NEVER_DIALS.iter().any(|(p, _)| *p == rel) {
            continue;
        }
        for (name, read) in skipping(&src) {
            if GIVEN_REACHED.iter().any(|(p, n, _)| *p == rel && *n == name) {
                given.push((rel.clone(), name));
            } else {
                bad.push(format!("{rel}: {name} reads {read:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "these read a provider's address or key without ProviderStore::reach: {bad:#?}");
    for must in ["kagent-providers/src/client.rs", "kagent-providers/src/discovery.rs", "kagent-providers/src/embeddings.rs", "kagent-providers/src/decide.rs", "kagentd/src/decider.rs", "kagentd/src/api/providers.rs", "kagentd/src/markets/model.rs", "kagentd/src/media/image.rs", "kagentd/src/memory/embedder.rs", "kagentd/src/screen.rs", "kagentd/src/screen_watch/env.rs", "kagentd/src/local_models/router_view.rs"] {
        // screen_watch/vision.rs left this list in stage C: its look at a router model goes through `ProvidersClient` (client.rs, above),
        // which reaches; it no longer turns a router model into an address itself (local-models.md section 13C.2).
        assert!(dialers.iter().any(|d| d == must), "{must} reaches: {dialers:#?}");
    }
    // An entry of the lists that no longer reads an address without reaching is taken off.
    for (p, n, why) in GIVEN_REACHED {
        assert!(given.iter().any(|(gp, gn)| gp == p && gn == n), "{p}: {n} ({why}) no longer reads an address without reaching: take it off the list");
    }
    for (p, why) in NEVER_DIALS {
        let text = std::fs::read_to_string(root.join(p)).unwrap_or_else(|_| panic!("{p} ({why}) is gone: take it off the list"));
        assert!(!skipping(&text).is_empty(), "{p} reads no address without reaching any more: take it off the list");
    }
}

#[test]
fn the_walk_sees_a_new_caller_that_skips_the_reach() {
    let one = |code: &str| skipping(code).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
    assert_eq!(one("fn f(r: R) { let url = format!(\"{}/chat\", r.provider.api.base_url); }"), ["f"]);
    assert!(one("async fn f() { let _f = store.reach(&mut r).await?; let url = r.provider.api.base_url; }").is_empty());
    assert!(one("fn f() {}").is_empty());
    // One function that reaches does not clear another of the same file.
    assert_eq!(one("async fn a() { store.reach(&mut r).await?; r.provider.api_key }\nfn b(r: R) -> String { r.provider.api_key.clone() }"), ["b"]);
    // The helpers that return an address count; a longer name that ends the same does not.
    assert_eq!(one("fn a(p: P) { get(routing::models_url(&p.api)) }\nfn b(a: A) { kagent_providers::router::root_of(&a.base) }\nfn c(x: X) { sysroot_of(&x) }"), ["a", "b"]);
    // Production code after an inline test module is still read; a test helper, comments and strings are not.
    assert_eq!(one("#[cfg(test)]\nmod tests { fn t(r: R) { r.provider.api_key } }\nfn after(r: R) { r.provider.api_key }"), ["after"]);
    assert!(one("#[cfg(test)]\nfn helper(r: R) { r.provider.api_key }\n// r.provider.api_key\nfn s() { \"r.provider.api_key\"; r#\"x.api_key\"#; '}'; }").is_empty());
    // Code outside every function is read too.
    assert_eq!(one("static S: &str = X.api_key;"), ["(outside a function)"]);
}

#[test]
fn the_walk_follows_module_declarations_not_file_names() {
    let dir = tempfile::tempdir().unwrap();
    let w = |rel: &str, text: &str| {
        let p = dir.path().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    w("main.rs", "mod fake;\nmod a;\n#[cfg(test)]\nmod tests;\n#[cfg(test)]\n#[path = \"x_checks.rs\"]\nmod checks;\n#[path = \"elsewhere/b.rs\"]\npub(crate) mod b;\n");
    w("fake.rs", "");
    w("a/mod.rs", "pub mod testing;\n#[cfg(test)]\nmod inner;\n");
    w("a/testing.rs", "");
    w("a/inner.rs", "");
    w("tests.rs", "mod deeper;\n");
    w("tests/deeper.rs", "");
    w("x_checks.rs", "");
    w("elsewhere/b.rs", "// mod not_a_module;\nconst S: &str = \"mod nor_this;\";\n");
    let got: Vec<String> = production_files(&dir.path().join("main.rs")).iter().map(|p| p.strip_prefix(dir.path()).unwrap().display().to_string()).collect();
    assert_eq!(got, ["a/mod.rs", "a/testing.rs", "elsewhere/b.rs", "fake.rs", "main.rs"]);
}
