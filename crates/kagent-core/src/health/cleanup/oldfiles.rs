//! Old large files (docs/specs/health.md section 7.2, group `old`): regular files in the home folder over a size that were not read or
//! changed for a long time. Moved to the trash only, never unlinked. The never-touched rules are `guard::old_file_ok`.

use std::os::unix::fs::MetadataExt;
use std::path::Path;

use super::guard;
use super::model::*;
use super::scan::{self, Visit};
use super::Cx;

pub fn list(cx: &Cx) -> GroupList {
    let home = cx.env.home.clone();
    let (min, idle) = (cx.params.old_min_bytes(), cx.params.old_days() * 86_400);
    let holders = cx.holders();
    let mut items: Vec<Item> = Vec::new();
    let end = scan::walk(&home, 10, &cx.budget, &mut |p, m, _| {
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if name.starts_with('.') || guard::is_kagent_own(p, &home, &cx.keep) {
            return Visit::Skip;
        }
        if m.is_dir() {
            // A version-controlled tree is not entered.
            return if [".git", ".hg", ".svn"].iter().any(|v| std::fs::symlink_metadata(p.join(v)).is_ok()) { Visit::Skip } else { Visit::Go };
        }
        if !m.is_file() || m.blocks() * 512 < min || m.uid() != cx.env.uid || cx.env.now - m.mtime().max(m.atime()) < idle {
            return Visit::Go;
        }
        if guard::old_file_ok(p, &home, cx.env.uid, &cx.keep, None).is_err() {
            return Visit::Go;
        }
        let parent = p.parent().unwrap_or(Path::new("/")).to_path_buf();
        let last = m.mtime().max(m.atime());
        let mut item = Item::new(format!("old:{}", p.display()), "file", guard::clean_text(&name, 100), m.blocks() * 512)
            .path(p)
            .used(Some(last))
            .detail(guard::clean_text(&parent.strip_prefix(&home).map(|r| format!("~/{}", r.display())).unwrap_or_default(), 140));
        item.stamp = Some((m.blocks() * 512, m.mtime()));
        let held = holders.holding(p);
        items.push(if held.is_empty() {
            item.warn("Moved to the trash: gone for good once the trash is emptied.").plan(State::Warn, Plan::Trash { path: p.to_path_buf(), parent })
        } else {
            item.blocked(State::InUse, format!("a running process holds it (pid {})", held[0]))
        });
        Visit::Go
    });
    let mut list = GroupList::finish(Group::Old, items, cx.env.now);
    list.note = Some(match list.note.take() {
        Some(n) => format!("{n}. Last use is the later of the access and modification time; a disk mounted with noatime or relatime shows reads late."),
        None => "Last use is the later of the access and modification time; a disk mounted with noatime or relatime shows reads late.".into(),
    });
    if let Some(why) = end.partial {
        list = list.cut(why);
    }
    list
}
