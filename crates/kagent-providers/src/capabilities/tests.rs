use super::*;
use crate::config::{ApiConfig, ModelConfigPatch, ModelDetails, ProviderEntry, ProvidersFile};
use crate::discovery::roles_from_id;
use crate::listing::{self, Fetched, Source as ListSource};
use crate::store::ProviderStore;

fn row(id: &str, roles: &[&str]) -> ModelEntry {
    ModelEntry { id: id.into(), name: String::new(), enabled: true, roles: roles.iter().map(|r| r.to_string()).collect(), smart: true, config: ModelConfigPatch::default(), api_type: None, details: None, capabilities: Default::default(), roles_pinned: false, router_wrote: None, tags: Default::default() }
}

fn list(file: &str, source: ListSource) -> Vec<Fetched> {
    let raw = std::fs::read_to_string(format!("{}/tests/fixtures/{file}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    listing::parse(source, &serde_json::from_str(&raw).unwrap())
}

#[test]
fn the_lists_modalities_map_to_the_four_kinds() {
    assert_eq!(media_of(["text", "image/png", "image/webp", "audio/pcm", "video/mp4", "file", "text"]), vec![Medium::Text, Medium::Image, Medium::Audio, Medium::Video]);
    let l = list("opencode_models.json", ListSource::Opencode);
    let d = |id: &str| l.iter().find(|f| f.id == id).unwrap().details.clone().unwrap();
    assert_eq!((d("gpt-image-2.5-sunburst").inputs, d("gpt-image-2.5-sunburst").outputs), (vec![Medium::Text, Medium::Image], vec![Medium::Image]));
    assert_eq!(d("gpt-image-2.5-sunburst").image_price, Some(1.0), "the price of one image from `cost.image.output`");
    assert_eq!((d("gpt-transcribe").inputs, d("gpt-transcribe").outputs), (vec![Medium::Text, Medium::Audio], vec![Medium::Text]));
    assert_eq!(d("gemini-omni-1.2-flash").outputs, vec![Medium::Text, Medium::Video]);
    assert_eq!(d("gpt-5").image_price, None);
    let l = list("openrouter_models.json", ListSource::Openrouter);
    let o = l.iter().find(|f| f.id == "google/gemini-omni-1.2-flash").unwrap().details.clone().unwrap();
    assert_eq!((o.inputs, o.outputs), (vec![Medium::Text, Medium::Image, Medium::Video], vec![Medium::Text, Medium::Video]));
}

#[test]
fn the_effective_capabilities_come_from_the_owner_then_the_list_then_the_id_then_text_to_text() {
    let plain = row("some-model", &["chat"]);
    let (c, a, b) = plain.effective_capabilities();
    assert_eq!((c.input, c.output, a, b), (vec![Medium::Text], vec![Medium::Text], Source::Rules, Source::Rules));
    let tts = row("gpt-4o-mini-tts", &[]);
    let (c, ..) = tts.effective_capabilities();
    assert_eq!((c.input, c.output), (vec![Medium::Text], vec![Medium::Audio]), "the id says it");
    let mut listed = row("m", &["chat"]);
    listed.details = Some(ModelDetails { kind: "chat".into(), inputs: vec![Medium::Text, Medium::Image], outputs: vec![Medium::Text], tools: true, ..Default::default() });
    let (c, a, b) = listed.effective_capabilities();
    assert_eq!((c.input, c.tools, a, b), (vec![Medium::Text, Medium::Image], true, Source::List, Source::List));
    listed.capabilities = CapabilitiesPatch { output: Some(vec![Medium::Text, Medium::Audio]), tools: Some(false), ..Default::default() };
    let (c, a, b) = listed.effective_capabilities();
    assert_eq!((c.output, c.tools, a, b), (vec![Medium::Text, Medium::Audio], false, Source::List, Source::Owner), "the owner wins, key by key");
    let mut sees = row("x", &["chat"]);
    sees.config.supports_image = Some(true);
    assert_eq!(sees.effective_capabilities().0.input, vec![Medium::Text, Medium::Image], "Accepts images is an input kind");
}

#[test]
fn roles_follow_the_capabilities_until_the_owner_pins_them() {
    let mut m = row("flux-1", &[]);
    m.capabilities = CapabilitiesPatch { output: Some(vec![Medium::Image]), input: Some(vec![Medium::Text]), ..Default::default() };
    m.refresh_roles();
    assert_eq!(m.roles, ["image"], "makes images: the image job, no chat");
    m.capabilities = CapabilitiesPatch::default();
    m.refresh_roles();
    assert_eq!(m.roles, ["chat"], "text to text again");
    m.roles = vec!["live".into()];
    m.roles_pinned = true;
    m.capabilities.output = Some(vec![Medium::Text, Medium::Image]);
    m.refresh_roles();
    assert_eq!(m.roles, ["live", "image"], "pinned: chat and live as the owner set them, image follows the outputs");
}

/// Today's `providers.json` (schema 3, no capabilities), rows as the fetches and the dialog of today wrote them.
fn todays_file() -> ProvidersFile {
    let mut rows: Vec<ModelEntry> = Vec::new();
    // Plain list (Gemini, Ollama): the roles of the id.
    for id in ["models/gemini-2.5-flash", "gemini-3.5-flash-live", "models/gemini-2.5-flash-native-audio", "text-embedding-004", "gemini-2.5-flash-preview-tts", "models/imagen-4", "gemini-2.5-flash-image", "veo-3", "gemini-robotics-er", "qwen2.5:7b-instruct", "nomic-embed-text", "whisper-large-v3", "gpt-audio"] {
        rows.push(row(id, &roles_from_id(id).iter().map(String::as_str).collect::<Vec<_>>()));
    }
    // The owner's own choices: a model of a plain list he gave the live role too, one he took the chat role from, an image model he gave chat.
    rows.push(row("both-roles", &["chat", "live"]));
    rows.push(row("not-chat", &[]));
    rows.push(row("imagen-chat", &["chat"]));
    // The recorded lists of OpenCode and OpenRouter, as the fetch of today wrote them (roles from the list's kind, no modalities).
    for (file, source) in [("opencode_models.json", ListSource::Opencode), ("openrouter_models.json", ListSource::Openrouter)] {
        for f in list(file, source) {
            let mut details = f.details.clone().unwrap();
            details.inputs.clear();
            details.outputs.clear();
            details.image_price = None;
            let mut r = row(&f.id, &f.roles().unwrap().iter().map(String::as_str).collect::<Vec<_>>());
            r.details = Some(details);
            r.api_type = f.api_type;
            rows.push(r);
        }
    }
    let mut p = ProviderEntry { id: "p".into(), name: "P".into(), template_id: String::new(), enabled: true, api: ApiConfig::default(), api_key: String::new(), api_key_ref: None, models: rows, models_fetched_at: None, last_error: String::new(), caching: None, machine: None };
    p.api.base_url = "http://127.0.0.1:1/v1".into();
    ProvidersFile { schema_version: 3, order: vec!["p".into()], providers: [("p".to_string(), p)].into_iter().collect(), credentials: Default::default() }
}

#[test]
fn a_stored_file_of_today_keeps_every_roles_and_gains_only_the_image_job() {
    let dir = std::env::temp_dir().join(format!("kagent-caps-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("providers.json");
    let before = todays_file();
    let raw = serde_json::to_string(&before).unwrap();
    assert!(!raw.contains("capabilities") && !raw.contains("rolesPinned"), "a file of today has neither");
    std::fs::write(&path, &raw).unwrap();
    let catalog = ProviderStore::builtin_catalog().unwrap();
    let store = ProviderStore::load(&path, catalog.clone(), &[]).unwrap();
    let after = store.provider("p").unwrap();
    for (was, now) in before.providers["p"].models.iter().zip(&after.models) {
        let old: Vec<&String> = was.roles.iter().collect();
        let kept: Vec<&String> = now.roles.iter().filter(|r| *r != "image").collect();
        assert_eq!(kept, old, "{}: nothing a user had selected stops being selectable, and no job is added", was.id);
        if now.roles.iter().any(|r| r == "image") {
            assert!(now.makes_images(), "{}: the image job only for a model that makes images", was.id);
        }
        assert_eq!(now.enabled, was.enabled);
    }
    // Rows where the derivation differs from the stored roles are pinned; the others follow the capabilities.
    let pinned: Vec<&str> = after.models.iter().filter(|m| m.roles_pinned).map(|m| m.id.as_str()).collect();
    for id in ["both-roles", "not-chat", "imagen-chat"] {
        assert!(pinned.contains(&id), "{id} is pinned: {pinned:?}");
    }
    assert!(!pinned.contains(&"models/gemini-2.5-flash") && !pinned.contains(&"nomic-embed-text"), "{pinned:?}");
    // Image models of the id table get the image job; chat models do not.
    let roles = |id: &str| after.models.iter().find(|m| m.id == id).unwrap().roles.clone();
    assert_eq!(roles("models/imagen-4"), ["image"]);
    assert_eq!(roles("gemini-2.5-flash-image"), ["image"]);
    assert_eq!(roles("gemini-3.5-flash-live"), ["live"]);
    assert_eq!(roles("models/gemini-2.5-flash"), ["chat"]);
    assert_eq!(roles("imagen-chat"), ["chat", "image"], "kept as chat, and it does make images");
    // Idempotent: the file written and loaded again does not move.
    store.save().unwrap();
    let again = ProviderStore::load(&path, catalog, &[]).unwrap();
    assert_eq!(again.provider("p").unwrap().models, after.models);
    assert_eq!(again.providers().schema_version, 4);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_fresh_fetch_derives_the_roles_from_what_the_list_says() {
    let l = list("opencode_models.json", ListSource::Opencode);
    let mut p = todays_file().providers.remove("p").unwrap();
    p.models.clear();
    let merged = crate::discovery::merge_models(&p, l);
    let roles = |id: &str| merged.models.iter().find(|m| m.id == id).unwrap().roles.clone();
    assert_eq!(roles("gpt-5"), ["chat"]);
    assert_eq!(roles("gpt-image-2.5-sunburst"), ["image"]);
    assert!(roles("gpt-transcribe").is_empty() && roles("gemini-omni-1.2-flash").is_empty() && roles("gpt-live-1").is_empty(), "no job KAgent has");
    assert!(roles("text-embedding-3-small").is_empty());
}

#[test]
fn gemini_omni_makes_video_and_lyria_makes_music_but_a_chat_omni_or_a_speech_model_does_not() {
    let omni = row("gemini-omni-1.2-flash", &[]);
    let (c, ..) = omni.effective_capabilities();
    assert_eq!((c.input, c.output), (vec![Medium::Text, Medium::Image], vec![Medium::Video]));
    assert!(omni.makes_video() && !omni.makes_music() && !omni.makes_images());
    assert!(roles_from_id("gemini-omni-1.2-flash").is_empty(), "no chat role");
    // A chat model of the templates with "omni" in its id stays text to text.
    let qwen = row("qwen3.8-omni-flash", &["chat"]);
    assert!(!qwen.makes_video() && !qwen.makes_music());
    assert_eq!(qwen.effective_capabilities().0.output, vec![Medium::Text]);
    for id in ["lyria-4", "lyria-3.5", "lyria-3-clip-preview"] {
        let m = row(id, &[]);
        assert!(m.makes_music() && !m.makes_video(), "{id}");
    }
    // Speech and live voice make audio and are not music.
    for id in ["gpt-4o-mini-tts", "gemini-3.8-live", "gemini-2.5-flash-native-audio"] {
        assert!(!row(id, &[]).makes_music(), "{id}");
    }
    // The owner's word: a model he says makes video is a video model.
    let mut other = row("my-video-server", &[]);
    other.capabilities = CapabilitiesPatch { output: Some(vec![Medium::Video]), ..Default::default() };
    assert!(other.makes_video());
}
