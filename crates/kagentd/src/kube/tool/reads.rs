//! The answers of `kube` (kubernetes.md section 6). Each starts with the fence and names its cluster.

use kagent_core::tool::ToolContext;
use kagent_core::tools::exec::ExecResult;
use serde_json::Value;

use super::super::kubeconfig::{SignIn, NEEDS_CLOUD};
use super::super::run::{failure, Open};
use super::super::settings::{KubeCluster, KubeSection};
use super::super::table::{Checked, Plan, Scope, NOTHING, SECRET};
use super::super::{redact, render, text};
use super::KubeTool;

const EVENTS_MAX: usize = 50;
/// The events shown under a `get`.
const EVENTS_WITH_GET: usize = 10;
/// The most lines of a table of kubectl's own (`top`, a history).
const TABLE_MAX: usize = 200;

/// A read of one cluster.
struct Reader<'a> {
    tool: &'a KubeTool,
    ctx: &'a ToolContext,
    cfg: &'a KubeSection,
    open: Open,
}

impl Reader<'_> {
    async fn run(&self, plan: &Plan) -> Result<ExecResult, String> {
        self.tool.kube.runner.read(self.ctx, self.cfg, &self.open, plan).await
    }

    /// The output of a read that must succeed.
    async fn output(&self, plan: &Plan) -> Result<String, String> {
        let out = self.run(plan).await?;
        if out.success() { Ok(out.stdout) } else { Err(failure(&out)) }
    }

    async fn json(&self, plan: &Plan) -> Result<Value, String> {
        serde_json::from_str(&self.output(plan).await?).map_err(|_| "kubectl's answer could not be read".to_string())
    }

    async fn events(&self, plan: &Plan, max: usize) -> Result<Vec<String>, String> {
        let out = self.output(plan).await?;
        // With no event at all kubectl may print a sentence or nothing instead of an empty list.
        if !out.trim_start().starts_with('{') {
            return Ok(Vec::new());
        }
        let v = serde_json::from_str(&out).map_err(|_| "kubectl's answer could not be read".to_string())?;
        Ok(render::events(&redact::events(v)?, max))
    }

    async fn lines(&self, plan: &Plan) -> Result<Vec<String>, String> {
        Ok(match plan {
            Plan::Clusters => Vec::new(),
            Plan::List { kind, limit, .. } => {
                let all: Vec<String> = if kind.word == SECRET { table(&self.output(plan).await?) } else { redact::list(self.json(plan).await?, kind)?.iter().map(|o| render::list_line(o, kind)).collect() };
                let mut out = vec![format!("{} {}{}", all.len(), kind.plural, if kind.word == SECRET { " (namespace name type created; the values are never read)" } else { "" })];
                let more = all.len().saturating_sub(*limit);
                out.extend(all.into_iter().take(*limit));
                if more > 0 {
                    out.push(format!("{more} more: raise limit (at most 200) or name a namespace."));
                }
                out
            }
            Plan::Get { kind, name, scope } => {
                let mut out = render::detail(&redact::object(self.json(plan).await?, kind)?, kind);
                let place = if *scope == Scope::Cluster { Scope::All } else { scope.clone() };
                match self.events(&Plan::Events { scope: place, of: Some((kind, name.clone())), warnings_only: false }, EVENTS_WITH_GET).await {
                    Ok(e) if e.is_empty() => out.push("events: none".into()),
                    Ok(e) => {
                        out.push("events:".into());
                        out.extend(e);
                    }
                    Err(why) => out.push(format!("its events could not be read: {why}")),
                }
                out
            }
            Plan::Events { warnings_only, .. } => match self.events(plan, EVENTS_MAX).await? {
                e if e.is_empty() => vec![if *warnings_only { "no warnings (warnings_only: false shows the others)" } else { "no events" }.to_string()],
                e => e,
            },
            Plan::Logs { pod, tail, .. } => {
                let (block, count) = text::block(&self.output(plan).await?);
                if count == 0 { vec![format!("pod {pod} wrote nothing in this range")] } else { vec![format!("logs of pod {pod}, at most the last {tail} lines; known forms of secrets are removed:"), block] }
            }
            Plan::Top { .. } => match table(&self.output(plan).await?) {
                rows if rows.is_empty() => vec!["no numbers yet".into()],
                rows => std::iter::once("name | cpu | memory, as kubectl prints them:".to_string()).chain(rows).collect(),
            },
            Plan::RolloutHistory { .. } => table(&self.output(plan).await?.lines().map(redact::cause).collect::<Vec<_>>().join("\n")),
            Plan::RolloutStatus { .. } => {
                // A rollout that failed ends with an error code and still says what is wrong.
                let out = self.run(plan).await?;
                let said = text::free(&out.stdout, 300);
                if !out.success() && said.is_empty() {
                    return Err(failure(&out));
                }
                vec![if out.success() { said } else { format!("{said} (kubectl ended with an error: {})", text::free(&out.stderr, 300)) }]
            }
            Plan::CanI { .. } => {
                // The word is read, never the exit code (section 2, M1).
                let out = self.run(plan).await?;
                match out.stdout.split_whitespace().next() {
                    Some("yes") => vec!["yes".into()],
                    Some("no") => vec!["no".into()],
                    _ => vec![format!("unknown: {}", failure(&out))],
                }
            }
        })
    }
}

/// A table of kubectl's own: each line cleaned, its columns by one space.
fn table(out: &str) -> Vec<String> {
    out.lines().map(|l| text::free(l, 400)).filter(|l| !l.is_empty()).take(TABLE_MAX).collect()
}

impl KubeTool {
    /// The answer to a checked call. What a cluster or a kubeconfig said is in both results, so both carry the fence.
    pub(super) async fn read(&self, checked: Checked, ctx: &ToolContext) -> Result<String, String> {
        let cfg = self.kube.config();
        let Some(cluster) = checked.cluster else { return Ok(self.clusters(&cfg, ctx).await) };
        let head = format!("{}\n{}", text::FENCE, text::heading(&cluster));
        let open = self.kube.runner.open(ctx, &cfg, &cluster).await.map_err(|why| format!("{head}\nnot executed: {why}. {NOTHING}"))?;
        let reader = Reader { tool: self, ctx, cfg: &cfg, open };
        match reader.lines(&checked.plan).await {
            Ok(lines) => Ok(format!("{head}\n{}", lines.join("\n"))),
            Err(why) => Err(format!("{head}\nfailed: {why}")),
        }
    }

    /// Every listed cluster, with how it signs in. Reads the kubeconfig files through kubectl and reaches no cluster.
    async fn clusters(&self, cfg: &KubeSection, ctx: &ToolContext) -> String {
        let mut out = vec![text::FENCE.to_string(), format!("{} clusters listed by the owner, read only:", cfg.clusters.len())];
        for c in &cfg.clusters {
            let default = if cfg.default_name() == Some(c.name.as_str()) { ", the default" } else { "" };
            out.push(format!("- {}{default}: {}", text::heading(c), self.sign_in(cfg, ctx, c).await));
        }
        out.join("\n")
    }

    async fn sign_in(&self, cfg: &KubeSection, ctx: &ToolContext, c: &KubeCluster) -> String {
        match self.kube.runner.contexts(ctx, cfg, c.file()).await.and_then(|(_, _, all)| all.sign_in(&c.context)) {
            Ok(SignIn::InFile) => "can be read".into(),
            Ok(SignIn::Helper) => NEEDS_CLOUD.into(),
            Err(why) => format!("cannot be read: {why}"),
        }
    }
}
