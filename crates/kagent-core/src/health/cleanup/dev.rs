//! Developer caches (docs/specs/health.md section 7.2, group `dev`): the caches of the build and package tools, and the `target` folders of
//! Rust projects nobody touched for a while. Each is removed by the tool's own clean command when the tool is installed.

use std::path::{Path, PathBuf};

use super::guard;
use super::model::*;
use super::scan::{self, Visit};
use super::Cx;
use crate::health::walk;
use crate::platform::dirs::Dirs;

/// One known cache: where it is, what removes it.
pub struct Spec {
    pub id: &'static str,
    pub title: &'static str,
    pub path: PathBuf,
    pub state: State,
    pub warning: Option<&'static str>,
    /// Programs that may run the clean command (the first one installed is used) and its arguments after the program.
    pub tools: &'static [&'static str],
    pub args: &'static [&'static str],
    /// When no command can be used, the folder may be moved to the trash.
    pub trash: bool,
}

pub fn specs(d: &Dirs) -> Vec<Spec> {
    let s = |id, title, path: PathBuf, state, warning, tools, args, trash| Spec { id, title, path, state, warning, tools, args, trash };
    vec![
        s("cargo-registry-cache", "cargo: downloaded crates", d.cargo_home.join("registry/cache"), State::Warn, Some("The next build downloads the crates again (needs the network)."), &[], &[], true),
        s("cargo-registry-src", "cargo: unpacked crate sources", d.cargo_home.join("registry/src"), State::Warn, Some("Unpacked again from the downloaded crates at the next build."), &[], &[], true),
        s("npm", "npm cache", d.npm_cache.join("_cacache"), State::Safe, None, &["npm"], &["cache", "clean", "--force"], true),
        s("pnpm", "pnpm store", d.pnpm_store.clone(), State::Safe, Some("`pnpm store prune` removes only packages no project uses: the space freed can be smaller than the size shown."), &["pnpm"], &["store", "prune"], false),
        s("yarn", "yarn cache", d.yarn_cache.clone(), State::Safe, None, &["yarn"], &["cache", "clean"], true),
        s("pip", "pip cache", d.pip_cache.clone(), State::Safe, None, &["pip", "pip3"], &["cache", "purge"], true),
        s("go-build", "Go build cache", d.go_build.clone(), State::Safe, None, &["go"], &["clean", "-cache"], true),
        s("go-mod", "Go module cache", d.go_mod.clone(), State::Warn, Some("Modules are downloaded again when a build needs them (needs the network)."), &["go"], &["clean", "-modcache"], false),
        s("gradle", "Gradle caches", d.gradle_caches.clone(), State::Warn, Some("Dependencies are downloaded again at the next build (needs the network)."), &[], &[], true),
        s("maven", "Maven local repository", d.maven_repo.clone(), State::Warn, Some("May hold artifacts you installed by hand with `mvn install` that exist nowhere else."), &[], &[], true),
    ]
}

/// Every command shape the group may run for a known cache.
pub fn known_commands(d: &Dirs) -> Vec<Vec<String>> {
    specs(d).iter().flat_map(|s| s.tools.iter().map(|t| std::iter::once(*t).chain(s.args.iter().copied()).map(String::from).collect::<Vec<_>>())).collect()
}

/// The folders that may be moved to the trash.
pub fn trash_paths(d: &Dirs) -> Vec<PathBuf> {
    specs(d).into_iter().filter(|s| s.trash).map(|s| s.path).collect()
}

fn skip_name(name: &str) -> bool {
    name.starts_with('.') || name == "node_modules"
}

/// A Rust build folder that may be listed: named `target`, with the `CACHEDIR.TAG` cargo writes, next to a `Cargo.toml`, under the home,
/// not in a dot folder, not KAgent's.
pub fn target_ok(target: &Path, cx: &Cx) -> Result<PathBuf, String> {
    let home = &cx.env.home;
    if !guard::plain_absolute(target) || !target.starts_with(home) || target.file_name().is_none_or(|n| n != "target") {
        return Err("not a build folder named target under the home folder".into());
    }
    if guard::in_dot_folder(target, home) || target.components().any(|c| c.as_os_str() == "node_modules") || guard::is_kagent_own(target, home, &cx.keep) {
        return Err("in a folder that is never touched".into());
    }
    let m = std::fs::symlink_metadata(target).map_err(|e| format!("{}: {e}", target.display()))?;
    if !m.is_dir() {
        return Err("not a folder (a link is not followed)".into());
    }
    let project = target.parent().ok_or("no parent")?;
    let manifest = project.join("Cargo.toml");
    if !std::fs::symlink_metadata(&manifest).is_ok_and(|m| m.is_file()) || !std::fs::symlink_metadata(target.join("CACHEDIR.TAG")).is_ok_and(|m| m.is_file()) {
        return Err("no Cargo.toml next to it, or no CACHEDIR.TAG in it: not a cargo build folder".into());
    }
    Ok(manifest)
}

pub fn newest_in_build(target: &Path, manifest: &Path, cx: &Cx) -> Option<i64> {
    use std::os::unix::fs::MetadataExt;
    let tree = scan::newest_mtime(target, 3, &cx.budget);
    tree.max(std::fs::metadata(manifest).ok().map(|m| m.mtime()))
}

pub fn list(cx: &Cx) -> GroupList {
    let holders = cx.holders();
    let mut items = Vec::new();
    for spec in specs(&cx.dirs) {
        if cx.budget.stop().is_some() {
            break;
        }
        let Ok(meta) = std::fs::symlink_metadata(&spec.path) else { continue };
        let link = meta.file_type().is_symlink().then(|| std::fs::read_link(&spec.path).map(|t| t.display().to_string()).unwrap_or_default());
        let size = walk::size_of(&spec.path, Some(cx.budget.within(8)));
        let tool = spec.tools.iter().find(|t| cx.runner.has(t));
        let mut item = Item::new(format!("dev:{}", spec.id), "cache", spec.title, size.bytes).path(&spec.path).used(scan::newest_mtime(&spec.path, 2, &cx.budget));
        if let Some(w) = spec.warning {
            item = item.warn(w);
        }
        let parent = spec.path.parent().unwrap_or(Path::new("/")).to_path_buf();
        let held = holders.holding(&spec.path);
        item = if !held.is_empty() {
            item.blocked(State::InUse, format!("a running process holds it (pid {})", held.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(", ")))
        } else if let Some(tool) = tool {
            match &link {
                Some(t) => item.blocked(State::ListOnly, format!("a link to {}: the tool's own command would clean what it points at, so nothing is offered", guard::clean_text(t, 120))),
                None => item.plan(spec.state, Plan::Cmd(std::iter::once(*tool).chain(spec.args.iter().copied()).map(String::from).collect())),
            }
        } else if spec.trash {
            let mut i = item.plan(spec.state, Plan::Trash { path: spec.path.clone(), parent });
            if let Some(t) = &link {
                i.detail = format!("a link to {}: only the link is moved, the target stays", guard::clean_text(t, 120));
            } else if !spec.tools.is_empty() {
                i.detail = format!("{} is not installed: moved to the trash", spec.tools[0]);
            }
            i
        } else {
            item.blocked(State::ListOnly, format!("{} is not installed here: its own clean command is the only way offered", spec.tools.first().copied().unwrap_or("the tool")))
        };
        items.push(item);
    }
    let (targets, end) = idle_targets(cx);
    items.extend(targets);
    let mut list = GroupList::finish(Group::Dev, items, cx.env.now);
    if let Some(why) = end.partial {
        list = list.cut(why);
    }
    list
}

/// The idle `target` folders of Rust projects under the home.
fn idle_targets(cx: &Cx) -> (Vec<Item>, scan::WalkEnd) {
    let home = cx.env.home.clone();
    let idle_secs = cx.params.dev_days() * 86_400;
    let mut found: Vec<PathBuf> = Vec::new();
    let walk_budget = super::Budget { deadline: cx.budget.within(12), cancel: cx.budget.cancel.clone() };
    let end = scan::walk(&home, 5, &walk_budget, &mut |p, m, _| {
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if !m.is_dir() || skip_name(&name) {
            return Visit::Skip;
        }
        if name == "target" && p.join("CACHEDIR.TAG").is_file() && p.parent().is_some_and(|pr| pr.join("Cargo.toml").is_file()) {
            found.push(p.to_path_buf());
            return Visit::Skip;
        }
        Visit::Go
    });
    let holders = cx.holders();
    let mut items = Vec::new();
    for target in found {
        if cx.budget.stop().is_some() {
            break;
        }
        let Ok(manifest) = target_ok(&target, cx) else { continue };
        let newest = newest_in_build(&target, &manifest, cx);
        if newest.is_none_or(|t| cx.env.now - t < idle_secs) {
            continue;
        }
        let size = walk::size_of(&target, Some(cx.budget.within(6)));
        let project = target.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let mut item = Item::new(format!("dev:cargo-target:{}", target.display()), "build folder", format!("{} build folder", guard::clean_text(&project, 80)), size.bytes)
            .path(&target)
            .used(newest)
            .warn("The next build compiles the project again.")
            .detail(format!("idle for {} days or more", cx.params.dev_days()));
        item.stamp = Some((0, newest.unwrap_or(0)));
        let held = holders.holding(&target);
        item = if !held.is_empty() {
            item.blocked(State::InUse, format!("a running process holds it (pid {})", held.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(", ")))
        } else if cx.runner.has("cargo") {
            let argv = ["cargo", "clean", "--manifest-path", &manifest.display().to_string(), "--target-dir", &target.display().to_string()].map(String::from).to_vec();
            item.plan(State::Warn, Plan::Cmd(argv))
        } else {
            let parent = target.parent().unwrap_or(Path::new("/")).to_path_buf();
            item.plan(State::Warn, Plan::Trash { path: target.clone(), parent })
        };
        items.push(item);
    }
    (items, end)
}
