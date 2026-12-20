//! What the user is looking at and acting on (docs/specs/tools.md section 14):
//! `focus_context` (active window, its open files, clipboard files, recent files,
//! newest downloads), `clipboard` (get/set via Klipper); `input` (synthetic keyboard and mouse) is `input.rs`.

use std::path::PathBuf;

use async_trait::async_trait;
use serde_json::{json, Value};

use super::exec::exec;
use super::xdg;
use crate::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

/// `_NET_ACTIVE_WINDOW(WINDOW): window id # 0x5200078` -> `0x5200078`.
pub fn parse_active(out: &str) -> Option<String> {
    out.split('#').nth(1).map(|x| x.trim().to_string()).filter(|x| x.starts_with("0x") && x != "0x0")
}

/// Regular user files a process holds open (the video in a player, the PDF in a
/// viewer). Skips config, caches, libraries and devices.
pub fn interesting_open_file(path: &str, home: &str) -> bool {
    if !path.starts_with(home) || path.contains("/.") || path.ends_with(" (deleted)") {
        return false;
    }
    let lower = path.to_lowercase();
    !(lower.ends_with(".db") || lower.ends_with(".sqlite") || lower.ends_with(".lock") || lower.ends_with(".log") || lower.contains("/snap/"))
}

fn open_files(pid: u32) -> Vec<String> {
    let home = xdg::home().display().to_string();
    let mut v: Vec<String> = std::fs::read_dir(format!("/proc/{pid}/fd"))
        .map(|rd| rd.flatten().filter_map(|e| std::fs::read_link(e.path()).ok()).map(|p| p.display().to_string()).filter(|p| interesting_open_file(p, &home)).collect())
        .unwrap_or_default();
    v.sort();
    v.dedup();
    v.truncate(10);
    v
}

/// Clipboard text that is a file list (Dolphin copy) -> local paths.
pub fn clipboard_paths(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter_map(|l| xdg::uri_to_path(l).or_else(|| l.starts_with('/').then(|| l.to_string())))
        .filter(|p| std::path::Path::new(p).exists())
        .collect()
}

async fn clipboard_text(ctx: &ToolContext) -> Option<String> {
    crate::platform::desktop::clipboard_get(ctx).await
}

fn newest(dir: PathBuf, n: usize) -> Vec<String> {
    let mut v: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    let m = e.metadata().ok()?;
                    if !m.is_file() {
                        return None;
                    }
                    Some((m.modified().ok()?, e.path()))
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|a| std::cmp::Reverse(a.0));
    v.into_iter().take(n).map(|(t, p)| format!("{}  ({})", p.display(), chrono::DateTime::<chrono::Local>::from(t).format("%Y-%m-%d %H:%M"))).collect()
}

// ---------------------------------------------------------------- focus_context

pub struct FocusContext {
    contract: ToolContract,
}

impl FocusContext {
    pub fn new() -> Self {
        Self {
            contract: ToolContract::read_only(
                "focus_context",
                "Resolve 'this file', 'this window', 'what I'm looking at': the active window (title, app, files it has open), files copied to the clipboard (e.g. Ctrl+C in Dolphin), recently used files and the newest downloads. Clipboard text is only shown when include_clipboard_text is true.",
                json!({"type":"object","properties":{"include_clipboard_text":{"type":"boolean"}}}),
            ),
        }
    }
}

impl Default for FocusContext {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Tool for FocusContext {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let mut out = Vec::new();
        let root = exec(&ctx, &["xprop", "-root", "_NET_ACTIVE_WINDOW"]).run().await?;
        let wl = if crate::platform::wayland() { crate::platform::desktop::active_window_wayland(&ctx).await } else { None };
        if let Some(w) = &wl {
            out.push(format!("Active window: {} [{}] pid {}", w.title, w.class, w.pid));
            if let Ok(cwd) = std::fs::read_link(format!("/proc/{}/cwd", w.pid)) {
                out.push(format!("  working dir: {}", cwd.display()));
            }
            let files = open_files(w.pid);
            if !files.is_empty() {
                out.push(format!("  open files:\n{}", files.iter().map(|f| format!("    {f}")).collect::<Vec<_>>().join("\n")));
            }
        }
        match parse_active(&root.stdout).filter(|_| wl.is_none()) {
            Some(id) => {
                let p = exec(&ctx, &["xprop", "-id", &id, "_NET_WM_NAME", "WM_CLASS", "_NET_WM_PID"]).run().await?;
                let val = |k: &str| p.stdout.lines().find(|l| l.starts_with(k)).and_then(|l| l.split_once('=')).map(|(_, v)| v.trim().trim_matches('"').replace("\", \"", " / ")).unwrap_or_default();
                let pid: u32 = val("_NET_WM_PID").parse().unwrap_or(0);
                out.push(format!("Active window: {} [{}] pid {pid}", val("_NET_WM_NAME"), val("WM_CLASS")));
                if pid > 0 {
                    if let Ok(cwd) = std::fs::read_link(format!("/proc/{pid}/cwd")) {
                        out.push(format!("  working dir: {}", cwd.display()));
                    }
                    let files = open_files(pid);
                    if !files.is_empty() {
                        out.push(format!("  open files:\n{}", files.iter().map(|f| format!("    {f}")).collect::<Vec<_>>().join("\n")));
                    }
                }
            }
            None if wl.is_some() => {}
            None => out.push(format!("Active window: unknown ({})", if crate::platform::wayland() { "Wayland: on GNOME install the Window Calls extension" } else { "xprop failed" })),
        }
        match clipboard_text(&ctx).await {
            Some(t) => {
                let paths = clipboard_paths(&t);
                if !paths.is_empty() {
                    out.push(format!("Clipboard files:\n{}", paths.iter().map(|f| format!("  {f}")).collect::<Vec<_>>().join("\n")));
                } else if input.get("include_clipboard_text").and_then(Value::as_bool).unwrap_or(false) {
                    out.push(format!("Clipboard text: {}", crate::util::truncate_str(&t, 1_000)));
                } else if !t.is_empty() {
                    out.push(format!("Clipboard: text, {} chars (not shown)", t.chars().count()));
                }
            }
            None => out.push("Clipboard: unavailable (no Klipper, wl-clipboard or xclip)".into()),
        }
        let xbel = xdg::home().join(".local/share/recently-used.xbel");
        if let Ok(t) = std::fs::read_to_string(xbel) {
            let recent: Vec<(String, String)> = xdg::parse_recent(&t, 40).into_iter().filter(|(p, _)| std::path::Path::new(p).exists()).take(8).collect();
            if !recent.is_empty() {
                out.push(format!("Recently used:\n{}", recent.iter().map(|(p, m)| format!("  {p}  ({})", m.get(..16).unwrap_or(m).replace('T', " "))).collect::<Vec<_>>().join("\n")));
            }
        }
        let dl = newest(xdg::user_dir("DOWNLOAD", "Downloads"), 5);
        if !dl.is_empty() {
            out.push(format!("Newest downloads:\n{}", dl.iter().map(|f| format!("  {f}")).collect::<Vec<_>>().join("\n")));
        }
        Ok(ToolOutput::ok(out.join("\n")))
    }
}

// ---------------------------------------------------------------- clipboard

pub struct Clipboard {
    contract: ToolContract,
}

impl Clipboard {
    pub fn new() -> Self {
        let mut contract = ToolContract::read_only(
            "clipboard",
            "Read the clipboard text, or put text on the clipboard (e.g. a command or an email draft for the user to paste).",
            json!({"type":"object","required":["action"],"properties":{"action":{"type":"string","enum":["get","set"]},"text":{"type":"string"}}}),
        )
        .mutating(SideEffect::System, Risk::Low);
        contract.needs_approval = false;
        Self { contract }
    }
}

impl Default for Clipboard {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Tool for Clipboard {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    fn assess(&self, input: &Value) -> CallAssessment {
        let a = CallAssessment::from_contract(&self.contract, format!("clipboard {}", s(input, "action")), "clipboard".into());
        if s(input, "action") == "get" { a.as_read_only() } else { a }
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        if s(&input, "action") == "set" {
            return Ok(match crate::platform::desktop::clipboard_set(&ctx, s(&input, "text")).await {
                Ok(()) => ToolOutput::ok(format!("clipboard set ({} chars)", s(&input, "text").chars().count())),
                Err(e) => ToolOutput::error(e),
            });
        }
        Ok(match clipboard_text(&ctx).await {
            Some(t) => ToolOutput::ok(crate::util::cut_with_note(&t, 8_000, "the clipboard holds more; ask the owner for the part that matters")),
            None => ToolOutput::error("clipboard unavailable (no Klipper, wl-clipboard or xclip)"),
        })
    }
}

pub use super::input::{activate_chain, enter_cmd, input_argv, regex_escape, ydotool_argv, Input};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_window_and_open_files() {
        assert_eq!(parse_active("_NET_ACTIVE_WINDOW(WINDOW): window id # 0x5200078").as_deref(), Some("0x5200078"));
        assert_eq!(parse_active("_NET_ACTIVE_WINDOW(WINDOW): window id # 0x0"), None);
        assert!(interesting_open_file("/home/u/Videos/film.mkv", "/home/u"));
        assert!(!interesting_open_file("/home/u/.cache/x", "/home/u"));
        assert!(!interesting_open_file("/usr/lib/libc.so", "/home/u"));
        assert!(!interesting_open_file("/home/u/places.sqlite", "/home/u"));
    }

    #[test]
    fn clipboard_file_lists() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a b.txt");
        std::fs::write(&f, "x").unwrap();
        let uri = super::super::media::to_uri(&f.display().to_string());
        assert_eq!(clipboard_paths(&format!("{uri}\nfile:///nope/zzz")), vec![f.display().to_string()]);
        assert!(clipboard_paths("hello world").is_empty());
    }
}
