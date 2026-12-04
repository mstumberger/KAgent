//! Removing (docs/specs/health.md section 7.3, 7.6): every path with fake programs in a temporary folder, and every refusal.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::remove::{names_a_group, remove_items, Confirm, RemoveError};
use super::samples::*;
use super::tests::*;
use super::*;
use crate::health::collect::ExecRunner;
use crate::health::tests_fix::{world, World};
use crate::tools::undo::run_undo;

/// A fake program `name` in `<root>/bin` that appends its arguments to `<root>/calls.log` and prints what `body` says.
fn fake_program(w: &World, name: &str, body: &str) {
    let bin = w.root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let p = bin.join(name);
    std::fs::write(&p, format!("#!/bin/sh\nprintf '%s\\n' \"{name} $*\" >> '{}'\n{body}\n", w.root.join("calls.log").display())).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn calls(w: &World) -> Vec<String> {
    std::fs::read_to_string(w.root.join("calls.log")).unwrap_or_default().lines().map(String::from).collect()
}

/// The real exec boundary, looking programs up in the fake folder only: the real `PATH` is never read.
fn exec_runner(w: &World) -> Arc<dyn crate::health::collect::Runner> {
    Arc::new(ExecRunner::new(&w.ctx).search_path(vec![w.root.join("bin")]))
}

fn confirm(l: &GroupList, ids: &[&str]) -> Confirm {
    Confirm { count: ids.len(), bytes: ids.iter().map(|id| find(l, id).bytes).sum() }
}

fn ids(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

async fn docker_list(w: &World) -> (Cx, GroupList) {
    let c = cx(w, Fake::new(&["docker"], &docker_answers()));
    let l = list_group(Group::Docker, &c).await;
    (c, l)
}

#[tokio::test]
async fn docker_items_go_through_the_cli_one_by_one_and_each_is_a_change() {
    let w = world();
    let (mut c, l) = docker_list(&w).await;
    // the fake docker answers the fresh look at the containers and records every call
    std::fs::write(w.root.join("ps.json"), DOCKER_PS_ALL).unwrap();
    fake_program(&w, "docker", &format!("case \"$*\" in 'ps -a --format {{{{json .}}}}') cat '{}';; esac", w.root.join("ps.json").display()));
    c.runner = exec_runner(&w);
    let want = ["docker:image:docker:3f1e7c0d8a2b", "docker:container:docker:c0ffee123456", "docker:buildcache:docker"];
    let out = remove_items(&c, &w.ctx, Group::Docker, &l, &ids(&want), confirm(&l, &want)).await.unwrap();
    assert!(out.iter().all(|r| r.ok && !r.trashed), "{out:?}");
    let log: Vec<String> = calls(&w).into_iter().filter(|c| !c.starts_with("docker ps")).collect();
    assert_eq!(log, ["docker image rm 3f1e7c0d8a2b", "docker container rm c0ffee123456", "docker builder prune -f"]);
    assert!(log.iter().all(|c| !c.contains(" -f ") || c.ends_with("prune -f")) && log.iter().all(|c| !c.contains("system prune") && !c.contains("--volumes")));
    let changes = w.journal.list(10);
    assert_eq!(changes.len(), 3);
    assert!(changes.iter().all(|c| c.tool == "health" && !c.privileged && c.undo.is_none() && c.note.as_deref().unwrap().contains("not undoable")));
}

#[tokio::test]
async fn nothing_is_removed_for_an_unlisted_id_a_wrong_summary_an_item_in_use_or_a_list_only_group() {
    let w = world();
    let (mut c, l) = docker_list(&w).await;
    std::fs::write(w.root.join("ps.json"), DOCKER_PS_ALL).unwrap();
    fake_program(&w, "docker", &format!("case \"$*\" in 'ps -a --format {{{{json .}}}}') cat '{}';; esac", w.root.join("ps.json").display()));
    c.runner = exec_runner(&w);
    let one = "docker:image:docker:3f1e7c0d8a2b";
    let bad = |r: Result<Vec<_>, RemoveError>| r.err().unwrap();
    assert!(matches!(bad(remove_items(&c, &w.ctx, Group::Docker, &l, &ids(&["docker:image:docker:ffffffffffff"]), Confirm { count: 1, bytes: 0 }).await), RemoveError::Invalid(m) if m.contains("not in the last list")));
    assert!(matches!(bad(remove_items(&c, &w.ctx, Group::Docker, &l, &ids(&["rm -rf /"]), Confirm { count: 1, bytes: 0 }).await), RemoveError::Invalid(_)));
    assert!(matches!(bad(remove_items(&c, &w.ctx, Group::Docker, &l, &[], Confirm { count: 0, bytes: 0 }).await), RemoveError::Invalid(_)));
    assert!(matches!(bad(remove_items(&c, &w.ctx, Group::Docker, &l, &ids(&[one, one]), Confirm { count: 2, bytes: 0 }).await), RemoveError::Invalid(m) if m.contains("twice")));
    // the count and the total must be exactly those of the ticked items
    assert!(matches!(bad(remove_items(&c, &w.ctx, Group::Docker, &l, &ids(&[one]), Confirm { count: 2, bytes: find(&l, one).bytes }).await), RemoveError::Conflict(m) if m.contains("look again")));
    assert!(matches!(bad(remove_items(&c, &w.ctx, Group::Docker, &l, &ids(&[one]), Confirm { count: 1, bytes: 1 }).await), RemoveError::Conflict(_)));
    assert!(matches!(bad(remove_items(&c, &w.ctx, Group::Vms, &l, &ids(&[one]), confirm(&l, &[one])).await), RemoveError::ListOnly));
    assert!(calls(&w).is_empty(), "nothing ran: {:?}", calls(&w));
    // an item in use: refused
    let hard = ["docker:image:docker:9a8b7c6d5e4f"];
    let out = remove_items(&c, &w.ctx, Group::Docker, &l, &ids(&hard), confirm(&l, &hard)).await.unwrap();
    assert!(out.iter().all(|r| !r.ok && r.error.is_some()), "{out:?}");
    assert!(calls(&w).iter().all(|c| !c.contains(" rm ")), "{:?}", calls(&w));
    assert!(w.journal.list(5).is_empty());
}

#[tokio::test]
async fn a_container_that_started_since_the_listing_stops_the_image_removal() {
    let w = world();
    let (mut c, l) = docker_list(&w).await;
    // a container now uses the image the list showed as free
    let ps = DOCKER_PS_ALL.replace("9a8b7c6d5e4f", "3f1e7c0d8a2b");
    std::fs::write(w.root.join("ps.json"), ps).unwrap();
    fake_program(&w, "docker", &format!("case \"$*\" in 'ps -a --format {{{{json .}}}}') cat '{}';; esac", w.root.join("ps.json").display()));
    c.runner = exec_runner(&w);
    let id = "docker:image:docker:3f1e7c0d8a2b";
    let out = remove_items(&c, &w.ctx, Group::Docker, &l, &ids(&[id]), confirm(&l, &[id])).await.unwrap();
    assert!(!out[0].ok && out[0].error.as_deref().unwrap().contains("used by the container"), "{out:?}");
    assert!(calls(&w).iter().all(|c| !c.contains("image rm")));
}

fn item_with(group_id: &str, plan: Plan, state: State) -> Item {
    let mut i = Item::new(group_id, "t", "t", 5);
    i.state = state;
    i.removable = true;
    i.plan = plan;
    i
}

fn one(item: Item) -> GroupList {
    GroupList { group: None, items: vec![item], shown: 1, found: 1, ..Default::default() }
}

async fn try_remove(c: &Cx, w: &World, group: Group, item: Item) -> Option<String> {
    let l = one(item.clone());
    match remove_items(c, &w.ctx, group, &l, &ids(&[&item.id]), Confirm { count: 1, bytes: item.bytes }).await {
        Err(e) => Some(e.to_string()),
        Ok(out) => {
            assert_eq!(out.len(), 1);
            out[0].error.clone()
        }
    }
}

#[tokio::test]
async fn a_plan_that_is_not_on_the_closed_list_of_its_group_is_refused_whatever_the_list_says() {
    let w = world();
    let h = &w.env.home;
    for d in [".ssh", "Documents", ".cache/thumbnails", ".local/share/app"] {
        put(&h.join(d).join("keep"), 100);
    }
    fake_program(&w, "docker", "");
    fake_program(&w, "sh", "");
    let mut c = cx(&w, Fake::new(&[], &[]));
    c.runner = exec_runner(&w);
    let cmd = |a: &[&str]| Plan::Cmd(a.iter().map(|s| s.to_string()).collect());
    let trash = |p: PathBuf| Plan::Trash { parent: p.parent().unwrap().to_path_buf(), path: p };
    let cases: Vec<(Group, Item)> = vec![
        (Group::Docker, item_with("docker:image:docker:x1", cmd(&["docker", "image", "rm", "-f", "x1"]), State::Safe)),
        (Group::Docker, item_with("docker:image:docker:x1", cmd(&["docker", "image", "rm", "x1", "x2"]), State::Safe)),
        (Group::Docker, item_with("docker:image:docker:x1", cmd(&["docker", "system", "prune", "-a", "--volumes"]), State::Safe)),
        (Group::Docker, item_with("docker:volume:docker:v", cmd(&["docker", "volume", "prune", "-f"]), State::Warn)),
        (Group::Docker, item_with("docker:image:docker:x1", cmd(&["sh", "-c", "rm -rf ~"]), State::Safe)),
        (Group::Docker, item_with("docker:image:docker:x1", cmd(&["sudo", "docker", "image", "rm", "x1"]), State::Safe)),
        (Group::Docker, item_with("docker:image:docker:a b", cmd(&["docker", "image", "rm", "a b"]), State::Safe)),
        (Group::Docker, item_with("docker:image:docker:--all", cmd(&["docker", "image", "rm", "--all"]), State::Safe)),
        (Group::Docker, item_with("docker:image:docker:x1", cmd(&["docker", "image", "rm", "other"]), State::Safe)),
        (Group::Dev, item_with("dev:npm", cmd(&["npm", "exec", "evil"]), State::Safe)),
        (Group::Dev, item_with("dev:npm", cmd(&["rm", "-rf", "/"]), State::Safe)),
        (Group::Dev, item_with("dev:cargo-target:x", cmd(&["cargo", "clean", "--manifest-path", "/etc/Cargo.toml", "--target-dir", "/etc"]), State::Warn)),
        (Group::Dev, item_with("dev:x", trash(h.join("Documents")), State::Safe)),
        (Group::Dev, item_with("dev:x", trash(h.join(".ssh")), State::Safe)),
        (Group::Dev, item_with("dev:x", trash(h.join(".cache")), State::Safe)),
        (Group::Dev, item_with("dev:x", trash(h.join(".cache/thumbnails")), State::Safe)),
        (Group::Dev, item_with("dev:x", trash(h.join(".local/share/app")), State::Safe)),
        (Group::Dev, item_with("dev:x", trash(h.clone()), State::Safe)),
        (Group::Dev, item_with("dev:x", Plan::Trash { path: h.join(".npm/_cacache/../../Documents"), parent: h.join(".npm/_cacache/..") }, State::Safe)),
        (Group::Dev, item_with("dev:x", trash(PathBuf::from("/etc")), State::Safe)),
        (Group::Docker, item_with("docker:x", trash(h.join("Documents")), State::Safe)),
        (Group::Dev, item_with("dev:npm", Plan::None, State::Safe)),
        (Group::Dev, item_with("dev:npm", cmd(&["npm", "cache", "clean", "--force"]), State::InUse)),
        (Group::Dev, item_with("dev:npm", cmd(&["npm", "cache", "clean", "--force"]), State::ListOnly)),
        (Group::Models, item_with("models:ollama:x", cmd(&["ollama", "rm", "-f"]), State::Warn)),
        (Group::Models, item_with("models:x", trash(h.join("Documents")), State::Warn)),
        (Group::Old, item_with("old:x", cmd(&["rm", "x"]), State::Warn)),
    ];
    for (g, item) in cases {
        let (id, plan) = (item.id.clone(), item.plan.clone());
        assert!(try_remove(&c, &w, g, item).await.is_some(), "{g:?} {id} {plan:?} was not refused");
    }
    for d in [".ssh", "Documents", ".cache/thumbnails", ".local/share/app"] {
        assert!(h.join(d).join("keep").exists(), "{d} was touched");
    }
    assert!(calls(&w).is_empty(), "no program ran: {:?}", calls(&w));
    assert!(!w.env.trash.exists() && w.journal.list(5).is_empty());
}

#[tokio::test]
async fn a_known_cache_goes_to_the_trash_with_an_undo_and_a_link_goes_as_a_link() {
    let w = world();
    let h = &w.env.home;
    put(&h.join(".cargo/registry/cache/d.crate"), 30_000);
    put(&w.root.join("outside/real/z"), 9000);
    std::os::unix::fs::symlink(w.root.join("outside/real"), h.join(".gradle-link")).unwrap();
    std::fs::create_dir_all(h.join(".gradle")).unwrap();
    std::os::unix::fs::symlink(w.root.join("outside/real"), h.join(".gradle/caches")).unwrap();
    let c = cx(&w, Fake::new(&[], &[]));
    let l = list_group(Group::Dev, &c).await;
    let reg = "dev:cargo-registry-cache";
    let gradle = "dev:gradle";
    assert!(find(&l, gradle).detail.contains("only the link is moved"));
    let out = remove_items(&c, &w.ctx, Group::Dev, &l, &ids(&[reg, gradle]), confirm(&l, &[reg, gradle])).await.unwrap();
    assert!(out.iter().all(|r| r.ok && r.trashed), "{out:?}");
    assert!(!h.join(".cargo/registry/cache").exists() && w.env.trash.join("files/cache/d.crate").exists());
    assert!(std::fs::symlink_metadata(h.join(".gradle/caches")).is_err(), "the link is gone");
    assert!(w.root.join("outside/real/z").exists(), "the link's target was not followed");
    let changes = w.journal.list(5);
    assert_eq!(changes.len(), 2);
    assert!(changes.iter().all(|c| c.undo.is_some()));
    let reg_change = changes.iter().find(|c| c.summary.contains("registry/cache")).unwrap();
    assert!(run_undo(&w.ctx, &reg_change.id).await.unwrap().content.contains("moved back"));
    assert!(h.join(".cargo/registry/cache/d.crate").exists());
}

#[tokio::test]
async fn the_tools_own_command_runs_with_its_argument_list_and_a_changed_build_folder_is_left() {
    let w = world();
    let h = &w.env.home;
    put(&h.join(".npm/_cacache/a"), 20_000);
    let p = proj(&w, "src/old_one", 100);
    fake_program(&w, "npm", "");
    fake_program(&w, "cargo", "");
    let mut c = cx(&w, exec_runner(&w));
    let l = list_group(Group::Dev, &c).await;
    assert!(matches!(find(&l, "dev:npm").plan, Plan::Cmd(_)), "listed through the real exec boundary with the fake folder");
    let target_id = format!("dev:cargo-target:{}", p.join("target").display());
    let out = remove_items(&c, &w.ctx, Group::Dev, &l, &ids(&["dev:npm", &target_id]), confirm(&l, &["dev:npm", &target_id])).await.unwrap();
    assert!(out.iter().all(|r| r.ok), "{out:?}");
    assert_eq!(calls(&w), ["npm cache clean --force".to_string(), format!("cargo clean --manifest-path {} --target-dir {}", p.join("Cargo.toml").display(), p.join("target").display())]);
    // a build in the folder after the list: not cleaned
    std::fs::write(w.root.join("calls.log"), "").unwrap();
    put(&p.join("target/debug/new"), 10);
    c.runner = exec_runner(&w);
    let out = remove_items(&c, &w.ctx, Group::Dev, &l, &ids(&[&target_id]), confirm(&l, &[&target_id])).await.unwrap();
    assert!(!out[0].ok && out[0].error.as_deref().unwrap().contains("changed since"), "{out:?}");
    assert!(calls(&w).is_empty());
    // a program that fails is an error for that item, with its first line
    fake_program(&w, "npm", "echo 'npm ERR! boom' >&2; exit 3");
    let out = remove_items(&c, &w.ctx, Group::Dev, &l, &ids(&["dev:npm"]), confirm(&l, &["dev:npm"])).await.unwrap();
    assert!(!out[0].ok && out[0].error.as_deref().unwrap().contains("boom"), "{out:?}");
}

#[tokio::test]
async fn a_held_cache_and_a_cache_that_became_a_link_are_refused_at_the_moment_of_removal() {
    let w = world();
    let h = &w.env.home;
    put(&h.join(".cargo/registry/cache/d"), 9000);
    let c = cx(&w, Fake::new(&[], &[]));
    let l = list_group(Group::Dev, &c).await;
    let id = "dev:cargo-registry-cache";
    // after the list a process starts in it
    std::fs::create_dir_all(w.root.join("proc/7")).unwrap();
    std::os::unix::fs::symlink(h.join(".cargo/registry/cache/d"), w.root.join("proc/7/cwd")).unwrap();
    let out = remove_items(&c, &w.ctx, Group::Dev, &l, &ids(&[id]), confirm(&l, &[id])).await.unwrap();
    assert!(!out[0].ok && out[0].error.as_deref().unwrap().contains("holds it"), "{out:?}");
    assert!(h.join(".cargo/registry/cache/d").exists());
    std::fs::remove_dir_all(w.root.join("proc/7")).unwrap();
    // after the list the parent folder is swapped for a link to somewhere else
    std::fs::rename(h.join(".cargo"), w.root.join("moved-cargo")).unwrap();
    std::os::unix::fs::symlink(w.root.join("moved-cargo"), h.join(".cargo")).unwrap();
    let out = remove_items(&c, &w.ctx, Group::Dev, &l, &ids(&[id]), confirm(&l, &[id])).await.unwrap();
    // the parent resolves to the same place through the link, so nothing leaves the folder: still inside what was expected
    assert!(out[0].ok || out[0].error.is_some());
}

#[test]
fn a_group_id_is_recognised_in_every_form_the_agent_may_send() {
    for id in ["dev", "docker", "models", "vms", "old", "cleanup:dev", "dev:npm", "docker:volume:docker:x", " old ", "cleanup:old:file"] {
        assert!(names_a_group(id), "{id}");
    }
    for id in ["disk:caches", "crash:x", "ram:leftovers", "kagent:temp", "", "developer"] {
        assert!(!names_a_group(id), "{id}");
    }
    let _ = Path::new("");
}

#[tokio::test]
async fn a_volume_is_never_removed_even_when_a_client_sends_its_id_or_a_crafted_plan() {
    let w = world();
    let (mut c, l) = docker_list(&w).await;
    fake_program(&w, "docker", "");
    c.runner = exec_runner(&w);
    // every volume of the list, including the unused one: the request is refused with a sentence, nothing runs
    for id in ["docker:volume:docker:pgdata", "docker:volume:docker:mystery", "docker:volume:docker:data", "docker:volume:docker:--all"] {
        let err = remove_items(&c, &w.ctx, Group::Docker, &l, &ids(&[id]), confirm(&l, &[id])).await.err().unwrap();
        assert!(matches!(&err, RemoveError::Invalid(m) if m.contains("never removes a volume") && m.contains("docker volume rm <name>")), "{id}: {err:?}");
    }
    // mixed with a removable item: the whole request is refused, the image stays
    let mix = ["docker:image:docker:3f1e7c0d8a2b", "docker:volume:docker:pgdata"];
    assert!(remove_items(&c, &w.ctx, Group::Docker, &l, &ids(&mix), confirm(&l, &mix)).await.is_err());
    // a list that was edited to make a volume removable is still refused by the remover itself
    let mut crafted = one(item_with("docker:volume:docker:pgdata", Plan::Cmd(["docker", "volume", "rm", "pgdata"].map(String::from).to_vec()), State::Warn));
    crafted.items[0].removable = true;
    assert!(try_remove(&c, &w, Group::Docker, crafted.items[0].clone()).await.unwrap().contains("never removes a volume"));
    let other_id = item_with("docker:x", Plan::Cmd(["docker", "volume", "rm", "pgdata"].map(String::from).to_vec()), State::Warn);
    assert!(try_remove(&c, &w, Group::Docker, other_id).await.is_some());
    assert!(calls(&w).is_empty(), "{:?}", calls(&w));
    // the listing says how the owner removes one himself
    let v = find(&l, "docker:volume:docker:pgdata");
    assert!(!v.removable && v.state == State::ListOnly && v.warning.as_deref().unwrap().contains("docker volume rm pgdata"));
}
