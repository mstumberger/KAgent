//! Starting kubectl (kubernetes.md section 4; security work): the owner's root-owned program, no shell, an argument list of `argv`, an
//! environment of five variables, no stdin, a time limit, and an output cap that ends the program.

use std::path::{Path, PathBuf};
use std::time::Duration;

use kagent_core::tool::ToolContext;
use kagent_core::tools::exec::{exec, ExecResult};

use super::argv::{self, Target};
use super::copy::Copy;
use super::kubeconfig::{Contexts, SignIn, NEEDS_CLOUD};
use super::settings::{KubeCluster, KubeSection};
use super::table::{Plan, NOTHING};
use super::text;

/// The most JSON one read may give.
pub const JSON_CAP: usize = 4 * 1024 * 1024;
/// More than the request's own limit, before the program is killed.
const GRACE_SEC: u64 = 10;

/// How kubectl is found (a test gives its own).
pub type Finder = Box<dyn Fn(&str) -> Result<PathBuf, String> + Send + Sync>;

/// A cluster that passed every check of section 4: only `Runner::open` makes one, so no read skips the sign-in check.
#[derive(Debug)]
pub struct Open {
    program: PathBuf,
    /// Removed when this is dropped, with the call.
    copy: Copy,
    context: String,
}

pub struct Runner {
    find: Finder,
}

impl Runner {
    pub fn new(find: Finder) -> Self {
        Self { find }
    }

    async fn start(&self, ctx: &ToolContext, cfg: &KubeSection, program: &Path, file: &Path, args: Vec<String>, cap: usize) -> anyhow::Result<ExecResult> {
        let mut own = ctx.clone();
        own.timeout = Duration::from_secs(u64::from(cfg.request_timeout_sec) + GRACE_SEC);
        let line: Vec<String> = std::iter::once(program.display().to_string()).chain(args).collect();
        exec(&own, &line).env_only(environment(file)).stop_at(cap).run().await
    }

    /// The contexts of a kubeconfig, asked from kubectl on a private copy of it. Its error text is never shown: it may quote the file.
    pub async fn contexts(&self, ctx: &ToolContext, cfg: &KubeSection, raw: &str) -> Result<(PathBuf, Copy, Contexts), String> {
        let program = (self.find)(&cfg.kubectl)?;
        let copy = Copy::of(raw)?;
        let out = self.start(ctx, cfg, &program, copy.file(), argv::config_view(copy.file()), JSON_CAP).await.map_err(|_| "kubectl could not be started".to_string())?;
        if !out.success() || out.capped {
            return Err(format!("kubectl cannot read the kubeconfig {raw}"));
        }
        let contexts = Contexts::parse(&out.stdout, copy.folder())?;
        Ok((program, copy, contexts))
    }

    /// The cluster, checked: a trusted kubectl, a usable file, a context that signs in with the file alone.
    pub async fn open(&self, ctx: &ToolContext, cfg: &KubeSection, cluster: &KubeCluster) -> Result<Open, String> {
        let (program, copy, contexts) = self.contexts(ctx, cfg, cluster.file()).await?;
        match contexts.sign_in(&cluster.context)? {
            SignIn::InFile => Ok(Open { program, copy, context: cluster.context.clone() }),
            SignIn::Helper => Err(format!("cluster '{}' {NEEDS_CLOUD}", cluster.name)),
        }
    }

    /// One read of the table on an open cluster. An `Err` is a sentence; what kubectl wrote on stderr stands in it scrubbed and cut.
    pub async fn read(&self, ctx: &ToolContext, cfg: &KubeSection, open: &Open, plan: &Plan) -> Result<ExecResult, String> {
        let target = Target { file: open.copy.file(), context: &open.context, timeout_sec: cfg.request_timeout_sec };
        let args = argv::read(plan, target, cfg.logs.max_bytes).ok_or_else(|| format!("this read has no kubectl command. {NOTHING}"))?;
        // kubectl's own limit cuts the logs first; ours is for one that does not keep to it.
        let cap = if matches!(plan, Plan::Logs { .. }) { cfg.logs.max_bytes as usize * 2 } else { JSON_CAP };
        let out = self.start(ctx, cfg, &open.program, open.copy.file(), args, cap).await.map_err(|e| if ctx.cancel.is_cancelled() { "cancelled".to_string() } else { format!("kubectl could not be started: {}", text::free(&e.to_string(), 120)) })?;
        if out.timed_out {
            return Err(format!("the cluster did not answer within {} seconds", cfg.request_timeout_sec));
        }
        if out.capped {
            return Err("too much output: name a namespace or a kind, or ask for fewer lines".into());
        }
        Ok(out)
    }
}

/// The whole environment of kubectl. `KUBECONFIG` is set beside the option, or the kubectl of k3s looks at its own file first; `KUBECTL_KUBERC`
/// off: such a file could add options to a command.
fn environment(file: &Path) -> Vec<(String, String)> {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
    [("HOME", home.as_str()), ("PATH", "/usr/bin:/bin"), ("LC_ALL", "C.UTF-8"), ("KUBECONFIG", &file.display().to_string()), ("KUBECTL_KUBERC", "false")].map(|(k, v)| (k.to_string(), v.to_string())).to_vec()
}

/// What a failed read says: kubectl's first words, scrubbed, one line, cut.
pub fn failure(out: &ExecResult) -> String {
    match text::free(&out.stderr, 300) {
        e if e.is_empty() => "kubectl ended with an error and said nothing".into(),
        e => format!("kubectl reports: {e}"),
    }
}
