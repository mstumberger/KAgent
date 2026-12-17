//! Virtual machines (docs/specs/health.md section 7.2, group `vms`): disk images of libvirt (user session), GNOME Boxes and VirtualBox, and
//! loose `.qcow2`, `.vdi`, `.vmdk`, `.iso` files over a size. Listed only: no item here is ever removable.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use super::guard::{self, clean_text};
use super::model::*;
use super::scan::{self, Visit};
use super::{Budget, Cx};

const WHERE_TO_REMOVE: &str = "A virtual machine is too easy to destroy to be removed from here. Remove it where it was made: virt-manager (Delete), GNOME Boxes (the machine's menu, Delete) or VirtualBox Manager (Remove, Delete all files).";

fn manager_of(path: &Path, cx: &Cx) -> &'static str {
    let d = &cx.dirs;
    if path.starts_with(d.data_home.join("libvirt")) {
        "libvirt (user session)"
    } else if path.starts_with(d.data_home.join("gnome-boxes")) {
        "GNOME Boxes"
    } else if path.starts_with(d.home.join("VirtualBox VMs")) {
        "VirtualBox"
    } else {
        "a loose disk image"
    }
}

pub fn list(cx: &Cx) -> GroupList {
    let holders = cx.holders();
    let mut found: Vec<PathBuf> = Vec::new();
    let mut partial = None;
    // The usual places: every image file in them, whatever its size.
    for folder in cx.dirs.vm_folders() {
        let b = Budget { deadline: cx.budget.within(5), cancel: cx.budget.cancel.clone() };
        let end = scan::walk(&folder, 3, &b, &mut |p, m, _| {
            if m.is_file() && guard::is_vm_image(p) {
                found.push(p.to_path_buf());
            }
            Visit::Go
        });
        partial = partial.or(end.partial);
    }
    // Loose files over the size, in the home, not in a dot folder.
    let min = cx.params.vm_min_bytes();
    let b = Budget { deadline: cx.budget.within(10), cancel: cx.budget.cancel.clone() };
    let end = scan::walk(&cx.env.home, 5, &b, &mut |p, m, _| {
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if name.starts_with('.') || name == "node_modules" {
            return Visit::Skip;
        }
        if m.is_file() && guard::is_vm_image(p) && m.blocks() * 512 >= min && !found.iter().any(|f| f == p) {
            found.push(p.to_path_buf());
        }
        Visit::Go
    });
    partial = partial.or(end.partial);
    let items: Vec<Item> = found
        .iter()
        .filter_map(|p| {
            let m = std::fs::symlink_metadata(p).ok()?;
            let name = p.file_name()?.to_string_lossy().to_string();
            let held = holders.holding(p);
            let state = if held.is_empty() { State::ListOnly } else { State::InUse };
            let mut item = Item::new(format!("vms:{}", p.display()), "disk image", clean_text(&name, 100), m.blocks() * 512).path(p).used(Some(m.mtime().max(m.atime()))).detail(manager_of(p, cx));
            item = item.blocked(state, if held.is_empty() { WHERE_TO_REMOVE.to_string() } else { format!("a running program holds it (pid {}): a machine is running. {WHERE_TO_REMOVE}", held[0]) });
            Some(item)
        })
        .collect();
    let mut list = GroupList::finish(Group::Vms, items, cx.env.now);
    list.note = Some(WHERE_TO_REMOVE.to_string());
    if let Some(why) = partial {
        list = list.cut(why);
    }
    list
}
