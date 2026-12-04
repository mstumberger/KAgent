//! Docker and Podman (docs/specs/health.md section 7.2, group `docker`): dangling images, stopped containers, unused volumes and the build
//! cache. Read through the CLI's JSON output; removed one item at a time through the CLI. Never `-f`, `-a`, `--volumes` or `system prune`.

use super::docker_parse as p;
use super::guard::{clean_text, valid_ref};
use super::model::*;
use super::Cx;
use crate::health::collect::Ran;

pub const TOOLS: [&str; 2] = ["docker", "podman"];

/// Commands for the owner when the CLI cannot reach the daemon without root. No volume command.
pub fn owner_commands(tool: &str) -> Vec<OwnerCommand> {
    let mut cmds = vec!["image prune", "container prune"];
    if tool == "docker" {
        cmds.push("builder prune");
    }
    cmds.into_iter().map(|c| OwnerCommand { text: format!("sudo {tool} {c}") }).collect()
}

enum Said<T> {
    Ok(T),
    /// Not installed.
    Missing,
    Denied(String),
    Failed(String),
}

async fn run_rows<T>(cx: &Cx, argv: &[&str], parse: impl FnOnce(&str) -> Result<T, String>) -> Said<T> {
    match cx.runner.run(argv).await {
        Ran::Missing(_) => Said::Missing,
        Ran::Failed { text, .. } if p::access_denied(&text) => Said::Denied(text),
        Ran::Failed { text, .. } => Said::Failed(text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("failed").chars().take(160).collect()),
        Ran::Out(o) => match parse(&o) {
            Ok(v) => Said::Ok(v),
            Err(e) => Said::Failed(format!("its output could not be read: {e}")),
        },
    }
}

pub async fn list(cx: &Cx) -> GroupList {
    let (mut items, mut reasons, mut commands) = (Vec::new(), Vec::new(), Vec::new());
    let mut any_tool = false;
    for tool in TOOLS {
        if !cx.runner.has(tool) {
            continue;
        }
        any_tool = true;
        match list_tool(cx, tool).await {
            Ok(mut i) => items.append(&mut i),
            Err((why, denied)) => {
                reasons.push(why);
                if denied {
                    commands.extend(owner_commands(tool));
                }
            }
        }
    }
    if !any_tool {
        return GroupList::unavailable(Group::Docker, "not available: docker is not installed (podman neither)");
    }
    if items.is_empty() && !reasons.is_empty() {
        let mut l = GroupList::unavailable(Group::Docker, format!("not available: {}", reasons.join("; ")));
        l.owner_commands = commands;
        return l;
    }
    let mut l = GroupList::finish(Group::Docker, items, cx.env.now);
    l.owner_commands = commands;
    if !reasons.is_empty() {
        l.note = Some(format!("not available: {}", reasons.join("; ")));
    }
    l
}

/// One tool's items; the error is the reason and whether the cause is a lack of access.
async fn list_tool(cx: &Cx, tool: &str) -> Result<Vec<Item>, (String, bool)> {
    let denied = |t: String| (format!("{tool} needs root or the {tool} group here ({})", clean_text(t.lines().next().unwrap_or(""), 100)), true);
    let failed = |e: String| (format!("{tool}: {e}"), false);
    // The containers of every state: what an image and a volume are used by.
    let refs = match run_rows(cx, &[tool, "ps", "-a", "--format", "{{json .}}"], p::parse_refs).await {
        Said::Ok(r) => r,
        Said::Denied(t) => return Err(denied(t)),
        Said::Failed(e) => return Err(failed(e)),
        Said::Missing => return Err(failed("is not installed".into())),
    };
    let mut items = Vec::new();
    if cx.budget.stop().is_none() {
        if let Said::Ok(images) = run_rows(cx, &[tool, "images", "--filter", "dangling=true", "--format", "{{json .}}"], p::parse_images).await {
            for i in images {
                items.push(image_item(tool, &i, &refs));
            }
        }
    }
    if cx.budget.stop().is_none() {
        let argv = [tool, "ps", "-a", "--size", "--filter", "status=exited", "--filter", "status=created", "--filter", "status=dead", "--format", "{{json .}}"];
        if let Said::Ok(cs) = run_rows(cx, &argv, p::parse_containers).await {
            items.extend(cs.iter().map(|c| container_item(tool, c)));
        }
    }
    if cx.budget.stop().is_none() {
        items.extend(volume_items(cx, tool, &refs).await);
    }
    if tool == "docker" && cx.budget.stop().is_none() {
        if let Said::Ok(Some(b)) = run_rows(cx, &["docker", "system", "df", "--format", "{{json .}}"], |o| Ok(p::build_cache_bytes(o))).await {
            if b > 0 {
                items.push(Item::new("docker:buildcache:docker", "build cache", "Docker build cache", b).detail("what a build keeps to go faster: the reclaimable part").plan(State::Safe, Plan::Cmd(["docker", "builder", "prune", "-f"].map(String::from).to_vec())));
            }
        }
    }
    Ok(items)
}

fn image_item(tool: &str, i: &p::Image, refs: &p::Refs) -> Item {
    let title = format!("image {} (dangling)", i.id);
    let item = Item::new(format!("docker:image:{tool}:{}", i.id), "image", title, i.bytes).detail(format!("{tool}, created {}", clean_text(&i.created, 60)));
    if let Some(user) = p::image_user(&i.id, refs) {
        return item.blocked(State::InUse, format!("used by the container {}", clean_text(user, 80)));
    }
    if !valid_ref(&i.id) {
        return item.blocked(State::ListOnly, "its id is not safe to pass to a program");
    }
    item.plan(State::Safe, Plan::Cmd([tool, "image", "rm", &i.id].map(String::from).to_vec()))
}

fn container_item(tool: &str, c: &p::Container) -> Item {
    let name = clean_text(&c.name, 80);
    let item = Item::new(format!("docker:container:{tool}:{}", c.id), "container", format!("container {name}"), c.bytes).detail(format!("{tool}, image {}, {}", clean_text(&c.image, 80), clean_text(&c.status, 60)));
    if !valid_ref(&c.id) {
        return item.blocked(State::ListOnly, "its id is not safe to pass to a program");
    }
    item.warn("Its own writable layer is lost. Volumes it used stay (and are listed as unused volumes).").plan(State::Warn, Plan::Cmd([tool, "container", "rm", &c.id].map(String::from).to_vec()))
}

async fn volume_items(cx: &Cx, tool: &str, refs: &p::Refs) -> Vec<Item> {
    let mut vols = None;
    if tool == "docker" {
        if let Said::Ok(Some(v)) = run_rows(cx, &["docker", "system", "df", "-v", "--format", "{{json .}}"], |o| Ok(p::parse_volumes_df(o))).await {
            vols = Some(v);
        }
    }
    let vols = match vols {
        Some(v) => v,
        None => {
            let argv: Vec<&str> = if tool == "docker" { vec![tool, "volume", "ls", "--filter", "dangling=true", "--format", "{{json .}}"] } else { vec![tool, "volume", "ls", "--format", "json"] };
            match run_rows(cx, &argv, p::parse_volume_ls).await {
                Said::Ok(v) => v,
                _ => return vec![],
            }
        }
    };
    vols.into_iter()
        .map(|v| {
            // Rootless podman keeps a volume under the home: its size is a walk of that folder.
            let bytes = v.bytes.or_else(|| {
                let mp = std::path::Path::new(&v.mountpoint);
                (v.mountpoint.starts_with('/') && mp.starts_with(&cx.env.home)).then(|| crate::health::walk::size_of(mp, Some(cx.budget.within(5))).bytes)
            });
            let name = clean_text(&v.name, 100);
            let mut item = Item::new(format!("docker:volume:{tool}:{}", v.name), "volume", format!("volume {name}"), bytes.unwrap_or(0)).detail(format!("{tool}{}", if bytes.is_none() { ", size unknown" } else { "" }));
            if v.refs > 0 || refs.mounts.iter().any(|m| *m == v.name || m.starts_with(&format!("{}/", v.name))) {
                return item.blocked(State::InUse, "a container mounts it");
            }
            if !valid_ref(&v.name) {
                return item.blocked(State::ListOnly, "its name is not safe to pass to a program");
            }
            item = item.warn("A volume is data: it is gone for good, and no container uses it now.");
            item.plan(State::Warn, Plan::Cmd([tool, "volume", "rm", &v.name].map(String::from).to_vec()))
        })
        .collect()
}
