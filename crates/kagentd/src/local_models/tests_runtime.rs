//! The runtimes against a fake Ollama and a fake `llama-server` (a shell script): registering a file, the
//! server on demand, its stop, and the measured speed (local-models.md sections 12 to 14). Nothing here
//! reaches a real Ollama or starts a real model server.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::llama_args::tests::HELP;
use super::pull::Refusal;
use super::tests::{gpu, rig, Rig};
use super::LocalModels;

const TINY: &[u8] = include_bytes!("fixtures/tiny.gguf");

fn put_model(r: &Rig, rel: &str) -> PathBuf {
    let p = r.lm.models_dir().join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, TINY).unwrap();
    p
}

/// A script that answers `--help` with the documented format and otherwise logs its arguments and stays up.
fn fake_server(dir: &Path, behaviour: &str) -> (PathBuf, PathBuf) {
    let log = dir.join("args.log");
    let bin = dir.join("llama-server");
    let script = format!("#!/bin/bash\nif [ \"$1\" = \"--help\" ]; then\ncat <<'EOF'\n{HELP}EOF\nexit 0\nfi\necho \"$@\" > '{}'\n{behaviour}\n", log.display());
    std::fs::write(&bin, script).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    (bin, log)
}

async fn wait_for(what: &str, ok: impl Fn() -> bool) {
    for _ in 0..500 {
        if ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("timeout: {what}");
}

fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.contains(") Z "))
}

fn state(lm: &LocalModels) -> Value {
    lm.server_view()
}

// ---- Ollama ----

#[tokio::test]
async fn a_file_is_registered_through_a_modelfile_and_appears_as_a_model_of_the_provider() {
    let r = rig(gpu(12288, 12000), 64000).await;
    let path = put_model(&r, "acme/Tiny-GGUF/Tiny-Q4_K_M.gguf");
    let name = r.lm.register_ollama(path.to_str().unwrap(), None).await.unwrap();
    assert_eq!(name, "kagent/tiny-q4_k_m");
    let create = r.ollama.seen_at("/api/create");
    assert_eq!(create.len(), 1);
    let body: Value = serde_json::from_str(&create[0].2).unwrap();
    assert_eq!(body["model"], "kagent/tiny-q4_k_m");
    assert_eq!(body["modelfile"], format!("FROM {}\nPARAMETER num_ctx 32768\n", path.display()), "the Modelfile points at the file");
    let on_disk = std::fs::read_to_string(r.lm.dirs.data.join("models/modelfiles/kagent__tiny-q4_k_m.Modelfile")).unwrap();
    assert_eq!(on_disk, body["modelfile"], "the same text is kept where the owner can read it");
    // The row of the provider: on, a chat role from the header, its context length.
    let p = r.lm.ollama_provider().unwrap();
    let row = p.models.iter().find(|m| m.id.starts_with("kagent/tiny-q4_k_m")).expect("a row");
    assert!(row.enabled && row.roles == vec!["chat".to_string()] && row.config.context_window == Some(32768), "{row:?}");
    assert_eq!(row.config.supports_image, Some(false));
    // The library says so, and registering twice is refused.
    let lib = r.lm.library_view(false).await;
    assert_eq!(lib["files"][0]["ollama"], json!({"registered": true, "name": "kagent/tiny-q4_k_m"}));
    assert!(matches!(r.lm.register_ollama(path.to_str().unwrap(), None).await, Err(Refusal::Conflict(m)) if m.contains("already registered")));
    assert!(path.exists());
}

#[tokio::test]
async fn unregistering_removes_the_model_from_ollama_and_keeps_the_file_and_is_refused_while_a_setting_names_it() {
    let r = rig(gpu(12288, 12000), 64000).await;
    let path = put_model(&r, "acme/Tiny-GGUF/Tiny-Q4_K_M.gguf");
    let name = r.lm.register_ollama(path.to_str().unwrap(), Some("kagent/mine")).await.unwrap();
    assert_eq!(name, "kagent/mine");
    let p = r.lm.ollama_provider().unwrap();
    let id = p.models.iter().find(|m| m.id.starts_with("kagent/mine")).unwrap().id.clone();
    r.settings.write().unwrap().chat_model = format!("{}::{id}", p.id);
    let err = r.lm.unregister_ollama(path.to_str().unwrap()).await.unwrap_err();
    assert!(matches!(&err, Refusal::Conflict(m) if m.contains("still set as chatModel")), "{err:?}");
    assert!(r.ollama.has(&id));
    r.settings.write().unwrap().chat_model = String::new();
    r.lm.unregister_ollama(path.to_str().unwrap()).await.unwrap();
    assert!(!r.ollama.has(&id), "gone from Ollama");
    assert!(r.lm.ollama_provider().unwrap().models.iter().all(|m| !m.id.starts_with("kagent/mine")), "gone from the provider");
    assert!(path.exists(), "the file is never deleted by this");
    assert!(matches!(r.lm.unregister_ollama(path.to_str().unwrap()).await, Err(Refusal::Missing(_))));
}

#[tokio::test]
async fn deleting_a_registered_file_unregisters_it_first() {
    let r = rig(gpu(12288, 12000), 64000).await;
    let path = put_model(&r, "acme/Tiny-GGUF/Tiny-Q4_K_M.gguf");
    r.lm.register_ollama(path.to_str().unwrap(), None).await.unwrap();
    r.lm.delete_file(path.to_str().unwrap(), 0).await.unwrap();
    assert!(!path.exists());
    assert!(r.ollama.state.lock().unwrap().models.is_empty(), "the model is gone from Ollama too");
    assert!(r.lm.ollama_name_of(path.to_str().unwrap()).is_none());
}

#[tokio::test]
async fn an_ollama_that_refuses_gives_its_words_and_the_command_to_run_by_hand() {
    let r = rig(gpu(12288, 12000), 64000).await;
    let path = put_model(&r, "acme/Tiny-GGUF/Tiny-Q4_K_M.gguf");
    r.ollama.reject_create("unknown parameter 'modelfile'");
    let err = r.lm.register_ollama(path.to_str().unwrap(), None).await.unwrap_err();
    let Refusal::Upstream(why) = err else { panic!("{err:?}") };
    assert!(why.contains("unknown parameter 'modelfile'") && why.contains("ollama create kagent/tiny-q4_k_m -f ") && why.contains(".Modelfile"), "{why}");
    assert!(r.lm.ollama_name_of(path.to_str().unwrap()).is_none(), "nothing is recorded");
    assert!(matches!(r.lm.register_ollama("/not/in/the/library.gguf", None).await, Err(Refusal::Missing(_))));
    assert!(matches!(r.lm.register_ollama(path.to_str().unwrap(), Some("bad name!")).await, Err(Refusal::Invalid(_))));
}

#[tokio::test]
async fn no_ollama_is_a_sentence_and_nothing_else_happens() {
    let mut r = rig(gpu(12288, 12000), 64000).await;
    let path = put_model(&r, "acme/Tiny-GGUF/Tiny-Q4_K_M.gguf");
    let closed = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", l.local_addr().unwrap())
    };
    Arc::get_mut(&mut r.lm).unwrap().base_override = Some(closed);
    let err = r.lm.register_ollama(path.to_str().unwrap(), None).await.unwrap_err();
    assert!(matches!(&err, Refusal::Conflict(m) if m.contains("Ollama is not reachable") && m.contains("does not install Ollama")), "{err:?}");
    assert!(r.lm.ollama_provider().is_none(), "not even a provider was added");
}

// ---- llama-server ----

#[tokio::test]
async fn without_llama_server_the_page_says_what_to_install_and_nothing_changes() {
    let mut r = rig(gpu(12288, 12000), 64000).await;
    Arc::get_mut(&mut r.lm).unwrap().llama.search_path = false;
    let path = put_model(&r, "acme/Tiny-GGUF/Tiny-Q4_K_M.gguf");
    let v = r.lm.view().await;
    let info = &v["runtimes"]["llamaServer"];
    assert_eq!(info["installed"], false);
    let hint = info["hint"].as_str().unwrap();
    assert!(hint.contains("not installed") && hint.contains("github.com/ggml-org/llama.cpp") && hint.contains("installs nothing"), "{hint}");
    let err = r.lm.start_server(path.to_str().unwrap(), false).await.unwrap_err();
    assert!(matches!(&err, Refusal::Conflict(m) if m.contains("llama-server is not installed")), "{err:?}");
    assert!(r.providers.providers().providers.is_empty(), "no provider was added");
    assert!(state(&r.lm).is_null());
}

#[tokio::test]
async fn the_installed_server_is_probed_and_started_with_the_arguments_the_fit_computed() {
    let mut r = rig(gpu(12288, 12000), 64000).await;
    let tools = tempfile::tempdir().unwrap();
    let (bin, log) = fake_server(tools.path(), "exec sleep 600");
    {
        let m = Arc::get_mut(&mut r.lm).unwrap();
        m.llama.bin = Some(bin);
        m.llama.http = false;
        m.llama.ready_timeout = Duration::from_secs(5);
    }
    // A 30 GB sparse model on one 12 GB card: part of it in RAM, the experts of some layers on the processor.
    let path = put_model(&r, "acme/Tiny-GGUF/Tiny-Q4_K_M.gguf");
    std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(30 * 1024 * 1024 * 1024).unwrap();
    let info = r.lm.view().await["runtimes"]["llamaServer"].clone();
    assert_eq!(info["installed"], true);
    assert_eq!(info["options"].as_array().unwrap().len(), 13, "every option of the table was found in the help: {info}");
    assert!(info["missing"].as_array().unwrap().is_empty());

    let started = r.lm.start_server(path.to_str().unwrap(), false).await.unwrap();
    assert_eq!(started["state"], "starting");
    wait_for("running", || state(&r.lm)["state"] == "running").await;
    let v = state(&r.lm);
    let (port, pid) = (v["port"].as_u64().unwrap(), v["pid"].as_u64().unwrap() as u32);
    assert!(alive(pid));
    wait_for("the arguments", || log.exists()).await;
    let args = std::fs::read_to_string(&log).unwrap();
    assert!(args.starts_with(&format!("--model {} --host 127.0.0.1 --port {port} --ctx-size 32768 --n-gpu-layers 999 --n-cpu-moe ", path.display())), "{args}");
    assert!(args.contains("--split-mode none --main-gpu 0 --alias tiny-q4_k_m --no-webui --parallel 1 --jinja"), "{args}");
    assert!(!args.contains("key") && !args.contains("0.0.0.0"), "{args}");
    // It is a model of an OpenAI-compatible local provider.
    let p = r.providers.providers().providers.values().find(|p| p.name == "llama.cpp (KAgent)").cloned().unwrap();
    assert_eq!((p.template_id.as_str(), p.api.base_url.clone()), ("custom", format!("http://127.0.0.1:{port}/v1")));
    assert!(p.models.iter().any(|m| m.id == "tiny-q4_k_m" && m.enabled && m.roles == vec!["chat".to_string()]), "{p:?}");
    assert!(r.lm.library_view(false).await["files"][0]["serving"]["port"].as_u64() == Some(port));
    // The record for a crashed daemon is there while it runs.
    assert!(r.lm.dirs.data.join("models/servers.json").exists());

    r.lm.stop_server().await.unwrap();
    wait_for("the process ends", || !alive(pid)).await;
    assert!(state(&r.lm).is_null() && !r.lm.dirs.data.join("models/servers.json").exists());
    assert!(matches!(r.lm.stop_server().await, Err(Refusal::Missing(_))));
}

#[tokio::test]
async fn a_server_that_ends_before_it_is_ready_is_a_failure_in_its_own_words() {
    let mut r = rig(gpu(12288, 12000), 64000).await;
    let tools = tempfile::tempdir().unwrap();
    let (bin, _log) = fake_server(tools.path(), "echo 'error: failed to load model: unsupported architecture' >&2\nexit 1");
    {
        let m = Arc::get_mut(&mut r.lm).unwrap();
        m.llama.bin = Some(bin);
        m.llama.http = false;
    }
    let path = put_model(&r, "acme/Tiny-GGUF/Tiny-Q4_K_M.gguf");
    r.lm.start_server(path.to_str().unwrap(), false).await.unwrap();
    wait_for("failed", || state(&r.lm)["state"] == "failed").await;
    let why = state(&r.lm)["error"].as_str().unwrap().to_string();
    assert!(why.contains("ended before it was ready") && why.contains("unsupported architecture"), "{why}");
    assert!(r.providers.providers().providers.is_empty(), "a server that never answered is not offered as a model");
    // A new start replaces the failed one.
    r.lm.start_server(path.to_str().unwrap(), false).await.unwrap();
}

#[tokio::test]
async fn an_idle_server_stops_and_so_does_one_at_shutdown() {
    let mut r = rig(gpu(12288, 12000), 64000).await;
    let tools = tempfile::tempdir().unwrap();
    let (bin, _log) = fake_server(tools.path(), "exec sleep 600");
    {
        let m = Arc::get_mut(&mut r.lm).unwrap();
        m.llama.bin = Some(bin);
        m.llama.http = false;
        m.llama.idle_check = Duration::from_millis(60);
        m.llama.idle_after = Some(Duration::from_millis(300));
    }
    let path = put_model(&r, "acme/Tiny-GGUF/Tiny-Q4_K_M.gguf");
    r.lm.start_server(path.to_str().unwrap(), false).await.unwrap();
    wait_for("running", || state(&r.lm)["state"] == "running").await;
    let pid = state(&r.lm)["pid"].as_u64().unwrap() as u32;
    wait_for("it stops by itself", || state(&r.lm).is_null()).await;
    wait_for("the process ends", || !alive(pid)).await;

    r.lm.start_server(path.to_str().unwrap(), false).await.unwrap();
    wait_for("running again", || state(&r.lm)["state"] == "running").await;
    let pid = state(&r.lm)["pid"].as_u64().unwrap() as u32;
    r.lm.shutdown().await;
    wait_for("the process ends at shutdown", || !alive(pid)).await;
}

#[tokio::test]
async fn a_server_a_crashed_daemon_left_is_stopped_at_the_next_start() {
    use std::os::unix::process::CommandExt;
    let r = rig(gpu(12288, 12000), 64000).await;
    let child = std::process::Command::new("bash").args(["-c", "exec -a llama-server sleep 60"]).process_group(0).spawn().unwrap();
    let pid = child.id();
    // Until bash has exec'd, the process is `bash -c ...`, which the daemon rightly does not take for a llama-server.
    wait_for("the fake has become llama-server", || std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|c| String::from_utf8_lossy(&c).starts_with("llama-server"))).await;
    let rec = json!({"pid": pid, "port": 1, "path": "/m/x.gguf"});
    std::fs::create_dir_all(r.lm.dirs.data.join("models")).unwrap();
    std::fs::write(r.lm.dirs.data.join("models/servers.json"), rec.to_string()).unwrap();
    r.lm.stop_leftover_server().await;
    let mut child = child;
    let status = tokio::task::spawn_blocking(move || child.wait()).await.unwrap().unwrap();
    assert!(!status.success(), "it was stopped by a signal");
    assert!(!r.lm.dirs.data.join("models/servers.json").exists());
    // A recorded pid that is not a llama-server (reused by another program) is left alone.
    let other = std::process::Command::new("sleep").arg("30").process_group(0).spawn().unwrap();
    std::fs::write(r.lm.dirs.data.join("models/servers.json"), json!({"pid": other.id(), "port": 1, "path": "/m/y.gguf"}).to_string()).unwrap();
    r.lm.stop_leftover_server().await;
    assert!(alive(other.id()), "not ours: not touched");
    let mut other = other;
    other.kill().unwrap();
    other.wait().unwrap();
}

// ---- measured speed ----

#[tokio::test]
async fn the_first_answer_of_a_registered_model_is_followed_by_one_measurement() {
    let r = rig(gpu(12288, 12000), 64000).await;
    let path = put_model(&r, "acme/Tiny-GGUF/Tiny-Q4_K_M.gguf");
    let name = r.lm.register_ollama(path.to_str().unwrap(), None).await.unwrap();
    r.ollama.load(&format!("{name}:latest"), 4096 * 1024 * 1024);
    let p = r.lm.ollama_provider().unwrap();
    let lib = r.lm.library_view(false).await;
    assert!(lib["files"][0]["measured"].is_null(), "not measured yet");

    // A model that is not from the library is never measured.
    r.lm.note_answer(&p.id, "qwen2.5:7b-instruct");
    r.lm.note_answer("some-cloud", "gpt");
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(r.ollama.seen_at("/api/generate").is_empty());

    r.lm.note_answer(&p.id, &format!("{name}:latest"));
    let key = path.to_string_lossy().into_owned();
    wait_for("the measurement", || r.lm.measured_of(&key).is_some()).await;
    let m = r.lm.measured_of(&key).unwrap();
    assert_eq!((m.tokens_per_second, m.memory_mb), (16.0, Some(4096)), "64 tokens in 4 s, and what Ollama says is loaded");
    let lib = r.lm.library_view(false).await;
    assert_eq!(lib["files"][0]["measured"]["tokensPerSecond"], 16.0);
    // The second answer does not measure again.
    r.lm.note_answer(&p.id, &format!("{name}:latest"));
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(r.ollama.seen_at("/api/generate").len(), 1);
    // The owner's list says it too, for the same repository and file.
    assert!(r.lm.measured_for("acme/Tiny-GGUF", "Tiny-Q4_K_M.gguf")["tokensPerSecond"] == 16.0);
    // And a new measurement replaces it.
    r.ollama.generates(100, 4_000_000_000);
    r.lm.measure_now(&key).await.unwrap();
    assert_eq!(r.lm.measured_of(&key).unwrap().tokens_per_second, 25.0);
}

#[tokio::test]
async fn measuring_needs_a_runtime_that_has_the_model() {
    let r = rig(gpu(12288, 12000), 64000).await;
    let path = put_model(&r, "acme/Tiny-GGUF/Tiny-Q4_K_M.gguf");
    assert!(matches!(r.lm.measure_now(path.to_str().unwrap()).await, Err(Refusal::Conflict(m)) if m.contains("register the file")));
    let _: Option<&LocalModels> = None;
}
