//! A fake kubectl for the tests: a script that writes its arguments (one line per call) and its environment to files, and prints what the test
//! laid out for the words it starts with. No cluster, no network, no real kubectl.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use kagent_core::testkit::write_program;
use kagent_core::tool::{Tool, ToolContext};
use serde_json::{json, Value};

use super::tool::KubeTool;
use super::Kube;
use crate::settings::Settings;

/// A credential that must appear nowhere.
pub const MARKER: &str = "MARKER-never-shown-7f3a";

/// The view of a kubeconfig with one user of each kind (written by hand after kubernetes.md section 2, M12; not recorded).
pub fn view() -> Value {
    json!({
        "kind": "Config", "apiVersion": "v1", "current-context": "default",
        "clusters": [{"name": "c", "cluster": {"server": "https://127.0.0.1:6443", "certificate-authority-data": "DATA+OMITTED"}}],
        "contexts": [
            {"name": "default", "context": {"cluster": "c", "user": "file"}},
            {"name": "arn:aws:eks:eu-west-1:1234:cluster/shop", "context": {"cluster": "c", "user": "aws"}},
            {"name": "old-gke", "context": {"cluster": "c", "user": "gcp"}},
            {"name": "orphan", "context": {"cluster": "c", "user": "nobody"}}
        ],
        "users": [
            {"name": "file", "user": {"token": MARKER, "password": MARKER, "exec": null}},
            {"name": "aws", "user": {"exec": {"command": "aws", "args": ["eks", "get-token"], "env": [{"name": "X", "value": MARKER}]}}},
            {"name": "gcp", "user": {"auth-provider": {"name": "gcp", "config": {"access-token": MARKER}}}}
        ]
    })
}

pub struct Rig {
    pub dir: tempfile::TempDir,
    pub settings: Arc<RwLock<Settings>>,
    pub kube: Arc<Kube>,
    pub tool: KubeTool,
}

/// The script. An answer is a file named after the first two words of the call (`get pods` is `get_pods`, `/` becomes `_`), else after the
/// first; `<name>.err` is printed on stderr, and `<name>.code` is its exit code.
fn script(dir: &Path) -> String {
    let d = dir.display();
    format!(
        "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\t' \"$a\"; done >> '{d}/calls'\necho >> '{d}/calls'\n/usr/bin/env > '{d}/env'\nn=$(printf '%s_%s' \"$1\" \"$2\" | tr '/' '_')\n[ -e '{d}/'\"$n\" ] || [ -e '{d}/'\"$n.err\" ] || n=$1\n[ -e '{d}/'\"$n.sh\" ] && . '{d}/'\"$n.sh\"\n[ -e '{d}/'\"$n\" ] && cat '{d}/'\"$n\"\n[ -e '{d}/'\"$n.err\" ] && cat '{d}/'\"$n.err\" >&2\n[ -e '{d}/'\"$n.code\" ] && exit $(cat '{d}/'\"$n.code\")\nexit 0\n"
    )
}

/// The tool over the fake, with a cluster `home` (context `default`), `prod` (the same, marked production) and `cloud` (a helper signs in).
pub fn rig(enabled: bool) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("kubectl");
    write_program(&program, script(dir.path()));
    let file = dir.path().join("kubeconfig.yaml");
    std::fs::write(&file, MARKER).unwrap();
    // As the owner's own file, whatever the umask of the machine is.
    std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap(); // not a program
    let file = file.display().to_string();
    let mut s = Settings::defaults();
    s.patch(json!({"kube": {"enabled": enabled, "defaultCluster": "home", "clusters": [
        {"name": "home", "kubeconfig": file, "context": "default"},
        {"name": "prod", "kubeconfig": file, "context": "default", "production": true},
        {"name": "cloud", "kubeconfig": file, "context": "arn:aws:eks:eu-west-1:1234:cluster/shop"}
    ]}}))
    .unwrap();
    let settings = Arc::new(RwLock::new(s));
    let cell: crate::web::SettingsCell = Default::default();
    let _ = cell.set(settings.clone());
    let kube = Kube::with_finder(cell, Box::new(move |_| Ok::<PathBuf, String>(program.clone())));
    let r = Rig { dir, settings, tool: KubeTool::new(kube.clone()), kube };
    r.answer("config_view", &view().to_string());
    r
}

pub fn ctx() -> ToolContext {
    ToolContext::standalone(std::time::Duration::from_secs(30), 64 * 1024)
}

impl Rig {
    pub fn answer(&self, words: &str, text: &str) {
        std::fs::write(self.dir.path().join(words), text).unwrap();
    }

    /// Every call so far, its arguments in order.
    pub fn calls(&self) -> Vec<Vec<String>> {
        let log = std::fs::read_to_string(self.dir.path().join("calls")).unwrap_or_default();
        log.lines().map(|l| l.split('\t').filter(|a| !a.is_empty()).map(String::from).collect()).collect()
    }

    /// The calls that would have reached a cluster: all but the look at the kubeconfig.
    pub fn sent(&self) -> Vec<Vec<String>> {
        self.calls().into_iter().filter(|c| c[0] != "config").collect()
    }

    pub fn environment(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("env")).unwrap_or_default()
    }

    pub fn patch(&self, v: Value) {
        self.settings.write().unwrap().patch(v).unwrap();
    }

    /// As the agent runs a call: the assessment, `precheck`, then the call when nothing refused it. The text, and whether it failed.
    pub async fn run(&self, input: Value) -> (String, bool) {
        assert!(self.tool.assess(&input).read_only, "every action only reads: {input}");
        if let Some(why) = self.tool.precheck(&input, &ctx()).await {
            return (why, true);
        }
        let out = self.tool.call(input, ctx()).await.unwrap();
        assert!(!out.content.contains(MARKER), "a secret reached an answer: {}", out.content);
        (out.content, out.is_error)
    }
}
