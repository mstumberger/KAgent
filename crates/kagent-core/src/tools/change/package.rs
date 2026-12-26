//! The `package` tool: search, info, install, remove, update and upgrade (moved from change.rs).

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use super::super::exec::exec;
use super::super::parse;
use super::super::privop::apply_root;
use crate::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};

pub struct Package {
    contract: ToolContract,
    /// The upgrade's simulation, for the card and the spoken sentence (`package_upgrade.rs`).
    sims: super::super::package_upgrade::Simulations,
    /// What the machine says after an upgrade (a test's stand-in, or the machine).
    after: std::sync::Arc<dyn super::super::package_upgrade::AfterUpgrade>,
}

impl Package {
    pub fn new() -> Self {
        Self {
            contract: ToolContract::read_only(
                "package",
                "Packages (apt, dnf or pacman, whatever this distro uses): search or show info (read-only), install/remove, and update the system through the root helper. To \"update the system\" call action update (refresh the package lists) and then action upgrade (install the available upgrades; never removes a package; securityOnly: true only on dnf). The approval card shows the package manager's dry run first; installs are undoable by removing what was added, removals by reinstalling; an upgrade is not undone.",
                json!({"type":"object","required":["action"],"properties":{
                    "action":{"type":"string","enum":["search","info","install","remove","update","upgrade"]},
                    "name":{"type":"string","description":"search term or package for info"},
                    "packages":{"type":"array","items":{"type":"string"},"description":"install/remove: package names (max 20)"},
                    "securityOnly":{"type":"boolean","description":"upgrade: only security updates (dnf only)"}
                }}),
            )
            .mutating(SideEffect::System, Risk::High)
            .privileged()
            .timeout(600_000, 900_000),
            sims: Default::default(),
            after: std::sync::Arc::new(super::super::package_upgrade::Machine),
        }
    }

    /// With what the machine says after an upgrade given by a test.
    #[cfg(test)]
    pub(crate) fn with_after(after: std::sync::Arc<dyn super::super::package_upgrade::AfterUpgrade>) -> Self {
        Self { after, ..Self::new() }
    }
}

impl Default for Package {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct PackageArgs {
    action: Option<String>,
    name: Option<String>,
    packages: Option<Vec<String>>,
    security_only: Option<bool>,
}

use crate::platform::packages::valid_name as valid_pkg;

/// Dry run without root where the package manager allows it.
fn local_simulation(pm: crate::platform::PackageManager, action: &str, pkgs: &[String]) -> Option<Vec<String>> {
    use crate::platform::PackageManager as P;
    let mut argv: Vec<String> = match (pm, action) {
        (P::Apt, _) => vec!["apt-get".into(), "-s".into(), action.into()],
        (P::Pacman, "install") => vec!["pacman".into(), "-S".into(), "--needed".into(), "--print".into(), "--print-format".into(), "%n %v".into()],
        (P::Pacman, _) => vec!["pacman".into(), "-R".into(), "--print".into(), "--print-format".into(), "%n %v".into()],
        _ => return None, // dnf needs root even to resolve
    };
    argv.push("--".into());
    argv.extend(pkgs.iter().cloned());
    Some(argv)
}

#[async_trait]
impl Tool for Package {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    fn assess(&self, input: &Value) -> CallAssessment {
        let pm = crate::platform::package_manager().name();
        let action = input.get("action").and_then(Value::as_str).unwrap_or("search");
        let pkgs = input.get("packages").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ")).unwrap_or_default();
        let summary = match action {
            "install" | "remove" => format!("{pm} {action} {pkgs}"),
            _ => format!("{pm} {action} {}", input.get("name").and_then(Value::as_str).unwrap_or("")),
        };
        let mut a = CallAssessment::from_contract(&self.contract, summary.clone(), summary);
        if action == "search" || action == "info" {
            a = a.as_read_only();
        }
        if action == "update" || action == "upgrade" {
            a = super::super::package_upgrade::assess(a, action, input, &self.sims);
        }
        a
    }
    async fn prime_with(&self, input: &Value, ctx: &ToolContext) {
        // The upgrade's numbers for the card and the spoken sentence: the helper's simulation, before `assess`.
        if input.get("action").and_then(Value::as_str) == Some("upgrade") && self.sims.get(input).is_none() {
            self.sims.refresh(input, ctx).await;
        }
    }
    async fn precheck(&self, input: &Value, ctx: &ToolContext) -> Option<String> {
        // No card and no spoken question for an update the installed helper cannot run (priv-ops.md section 6.7).
        match input.get("action").and_then(Value::as_str) {
            Some("update" | "upgrade") => super::super::package_upgrade::precheck(ctx).await,
            _ => None,
        }
    }
    async fn preview(&self, input: &Value, ctx: &ToolContext) -> Option<String> {
        let action = input.get("action").and_then(Value::as_str)?;
        if action == "update" || action == "upgrade" {
            return super::super::package_upgrade::preview(action, input, ctx, &self.sims).await;
        }
        let pkgs: Vec<String> = input.get("packages")?.as_array()?.iter().filter_map(Value::as_str).filter(|p| valid_pkg(p)).map(String::from).collect();
        if pkgs.is_empty() || !(action == "install" || action == "remove") {
            return None;
        }
        // The helper's dry run is the same code path as the real change.
        if let Ok(r) = super::super::privop::query_root(ctx, &json!({"op": "package", "action": action, "packages": pkgs, "dryRun": true})).await {
            if r.ok || !r.stdout.is_empty() {
                return Some(if r.stdout.trim().is_empty() { r.stderr } else { r.stdout });
            }
        }
        let pm = crate::platform::package_manager();
        let Some(argv) = local_simulation(pm, action, &pkgs) else {
            return Some(format!("{} {action} {} (dry run needs the root helper)", pm.name(), pkgs.join(" ")));
        };
        let r = exec(ctx, &argv).run().await.ok()?;
        let lines: Vec<&str> = r.stdout.lines().filter(|l| pm != crate::platform::PackageManager::Apt || l.starts_with("Inst ") || l.starts_with("Remv ") || l.contains("newly installed") || l.contains("to remove")).collect();
        Some(if lines.is_empty() { r.render() } else { lines.join("\n") })
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let args: PackageArgs = parse(input)?;
        let pm = crate::platform::package_manager();
        if pm == crate::platform::PackageManager::Unknown {
            return Ok(ToolOutput::error("no supported package manager (apt, dnf, pacman) found"));
        }
        match args.action.as_deref() {
            Some("search") => {
                let Some(name) = args.name.filter(|n| !n.trim().is_empty() && !n.trim().starts_with('-') && n.len() <= 100) else { return Ok(ToolOutput::error("search needs a name")) };
                let argv = crate::platform::packages::search_argv(pm, name.trim()).unwrap_or_default();
                let r = exec(&ctx, &argv).run().await?;
                Ok(search_reply(&r))
            }
            Some("info") => {
                let Some(name) = args.name.filter(|n| valid_pkg(n)) else { return Ok(ToolOutput::error("info needs a valid package name")) };
                let mut out = String::new();
                for argv in crate::platform::packages::info_argv(pm, &name) {
                    let r = exec(&ctx, &argv).run().await?;
                    if r.stdout.trim().is_empty() {
                        continue;
                    }
                    out.push_str(&format!("## {}\n{}\n{}", argv.join(" "), r.stdout.lines().take(30).collect::<Vec<_>>().join("\n"), crate::util::more_note(r.stdout.lines().count(), 30, "`shell` runs the same command for the rest")));
                }
                Ok(ToolOutput::ok(if out.is_empty() { format!("no package named {name}") } else { out }))
            }
            Some(action @ ("install" | "remove")) => {
                let pkgs = args.packages.unwrap_or_default();
                if pkgs.is_empty() || pkgs.len() > 20 || !pkgs.iter().all(|p| valid_pkg(p)) {
                    return Ok(ToolOutput::error("packages: 1-20 valid names required"));
                }
                let summary = format!("{} {action} {}", pm.name(), pkgs.join(" "));
                // One package operation at a time (priv-ops.md section 6.4).
                let _slot = match super::super::privstream::package_slot() {
                    Ok(s) => s,
                    Err(why) => return Ok(ToolOutput::error(why)),
                };
                apply_root(&ctx, "package", &summary, json!({"op": "package", "action": action, "packages": pkgs})).await
            }
            Some(action @ ("update" | "upgrade")) => super::super::package_upgrade::run(action, &json!({"securityOnly": args.security_only.unwrap_or(false)}), &ctx, self.after.as_ref()).await,
            _ => Ok(ToolOutput::error("action must be search, info, install, remove, update or upgrade")),
        }
    }
}

/// What `package search` answers: a failed search is not "no packages found" (agent-loop.md B.2, question 1)
/// and a cut list says so (question 4).
pub(super) fn search_reply(r: &super::super::exec::ExecResult) -> ToolOutput {
    let all = r.stdout.lines().count();
    let lines: Vec<&str> = r.stdout.lines().take(40).collect();
    if lines.is_empty() && !r.success() {
        return ToolOutput::error(format!("the package search failed, so this is not \"no packages found\": {}", r.render()));
    }
    if lines.is_empty() {
        return ToolOutput::ok("no packages found");
    }
    ToolOutput::ok(format!("{}\n{}", lines.join("\n"), crate::util::more_note(all, 40, "search for a longer name")).trim_end().to_string())
}
