//! KWin scripting (docs/specs/shell.md section 10.16): load, run and unload a script, on Plasma 6 and on Plasma 5.
//!
//! The scripts are written for KWin 6. KWin 5 has other names for the same things, runs a loaded script at another D-Bus path and comes
//! without `qdbus6`: a script sent to it as it is stops at its first line, so a window is not placed, maximized or closed. `for_kwin5`
//! renames what the daemon's scripts use; on KWin 6 a script is sent unchanged.

use tokio::sync::OnceCell;

use super::exec::{exec, ExecResult};
use crate::tool::ToolContext;

/// The D-Bus programs to try, in order: Qt 6's, then Qt 5's (Debian's `qdbus` is a chooser that starts it).
const PROGRAMS: [&str; 3] = ["qdbus6", "qdbus", "qdbus-qt5"];

/// How to talk to the KWin that runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Kwin {
    program: &'static str,
    major: u32,
}

/// `KWin version: 5.24.7` in KWin's support information -> 5.
fn parse_major(info: &str) -> Option<u32> {
    info.lines().find_map(|l| l.trim().strip_prefix("KWin version:")).and_then(|v| v.trim().split('.').next()?.parse().ok())
}

/// The running KWin, asked once: its major version does not change while the session lives. No answer is not kept, so the next call
/// asks again, and until then KWin 6 is taken.
async fn kwin(ctx: &ToolContext) -> Kwin {
    static FOUND: OnceCell<Kwin> = OnceCell::const_new();
    let ask = || async {
        for program in PROGRAMS {
            if let Ok(r) = exec(ctx, &[program, "org.kde.KWin", "/KWin", "org.kde.KWin.supportInformation"]).run().await {
                if let Some(major) = parse_major(&r.stdout).filter(|_| r.success()) {
                    return Ok(Kwin { program, major });
                }
            }
        }
        Err(())
    };
    FOUND.get_or_try_init(ask).await.copied().unwrap_or(Kwin { program: PROGRAMS[0], major: 6 })
}

/// The names of KWin 6 the daemon's scripts use, and KWin 5's (pure, tested).
const RENAMED: [(&str, &str); 6] = [
    ("workspace.windowList()", "workspace.clientList()"),
    ("workspace.windowAdded.", "workspace.clientAdded."),
    ("workspace.activeWindow", "workspace.activeClient"),
    ("w.maximizedChanged.", "w.clientMaximizedStateChanged."),
    // KWin 5 numbers the desktops from 1 and `workspace.desktops` is how many there are.
    ("workspace.desktops[", "kagentDesktops["),
    ("w.desktops = [d];", "w.desktop = d;"),
];

/// A script for KWin 6 as KWin 5 takes it (pure, tested).
pub fn for_kwin5(script: &str) -> String {
    let body = RENAMED.iter().fold(script.to_string(), |s, (six, five)| s.replace(six, five));
    if !body.contains("kagentDesktops[") {
        return body;
    }
    format!("var kagentDesktops = [];\nfor (var k = 1; k <= workspace.desktops; k++) kagentDesktops.push(k);\n{body}")
}

/// Where KWin puts a loaded script on D-Bus (pure, tested).
fn script_path(major: u32, id: i64) -> String {
    if major < 6 { format!("/{id}") } else { format!("/Scripting/Script{id}") }
}

/// A KWin script that stays loaded (it connects to a signal), until `unload_kwin_script`.
#[derive(Debug, Clone)]
pub struct LoadedScript {
    plugin: String,
    path: std::path::PathBuf,
}

/// Load and start a script. The script is `None` when KWin did not take it; the result is that of the load.
async fn start(ctx: &ToolContext, script: &str) -> anyhow::Result<(Option<LoadedScript>, ExecResult)> {
    let k = kwin(ctx).await;
    let text = if k.major < 6 { for_kwin5(script) } else { script.to_string() };
    let path = std::env::temp_dir().join(format!("kagent-kwin-{}.js", uuid::Uuid::new_v4().simple()));
    tokio::fs::write(&path, text).await?;
    let plugin = format!("kagent_{}", uuid::Uuid::new_v4().simple());
    let p = path.display().to_string();
    let load = exec(ctx, &[k.program, "org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.loadScript", &p, &plugin]).run().await;
    let id = load.as_ref().ok().filter(|l| l.success()).and_then(|l| l.stdout.trim().parse::<i64>().ok()).filter(|i| *i >= 0);
    let Some(id) = id else {
        let _ = tokio::fs::remove_file(&path).await;
        return Ok((None, load?));
    };
    let _ = exec(ctx, &[k.program, "org.kde.KWin", &script_path(k.major, id), "org.kde.kwin.Script.run"]).run().await;
    Ok((Some(LoadedScript { plugin, path }), load?))
}

/// Load, run and unload a KWin script. Returns (ok, loadScript result).
pub async fn run_kwin_script(ctx: &ToolContext, script: &str) -> anyhow::Result<(bool, ExecResult)> {
    let (loaded, load) = start(ctx, script).await?;
    if let Some(l) = &loaded {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        unload_kwin_script(ctx, l).await;
    }
    Ok((loaded.is_some(), load))
}

/// Load and run a KWin script and leave it loaded. `None` when KWin did not take it.
pub async fn load_kwin_script(ctx: &ToolContext, script: &str) -> Option<LoadedScript> {
    start(ctx, script).await.ok()?.0
}

/// Unload a script `load_kwin_script` left loaded and remove its file.
pub async fn unload_kwin_script(ctx: &ToolContext, script: &LoadedScript) {
    let k = kwin(ctx).await;
    let _ = exec(ctx, &[k.program, "org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.unloadScript", &script.plugin]).run().await;
    let _ = tokio::fs::remove_file(&script.path).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_major_version_is_read_from_the_support_information() {
        assert_eq!(parse_major("KWin Support Information:\n\nVersion\n=======\nKWin version: 5.24.7\nQt Version: 5.15.3\n"), Some(5));
        assert_eq!(parse_major("KWin version: 6.2.4\n"), Some(6));
        assert_eq!(parse_major("Qt Version: 5.15.3\n"), None);
    }

    #[test]
    fn a_script_runs_where_its_kwin_puts_it() {
        assert_eq!(script_path(5, 3), "/3");
        assert_eq!(script_path(6, 3), "/Scripting/Script3");
    }

    #[test]
    fn kwin5_gets_its_own_names() {
        let s = for_kwin5("workspace.windowAdded.connect(f);\nvar list = workspace.windowList();\nworkspace.activeWindow = w;\nw.maximizedChanged.connect(g);\n");
        assert_eq!(s, "workspace.clientAdded.connect(f);\nvar list = workspace.clientList();\nworkspace.activeClient = w;\nw.clientMaximizedStateChanged.connect(g);\n");
    }

    #[test]
    fn every_action_of_the_windows_tool_is_free_of_kwin6_names_on_kwin5() {
        for action in ["activate", "close", "minimize", "keep_above", "move_to_desktop"] {
            let s = for_kwin5(&crate::tools::apps::kwin_script(action, "x", 2));
            for six in ["windowList", "activeWindow", "windowAdded", "workspace.desktops[", "w.desktops"] {
                assert!(!s.contains(six), "{action} still says {six}: {s}");
            }
        }
        let mv = for_kwin5(&crate::tools::apps::kwin_script("move_to_desktop", "x", 2));
        assert!(mv.contains("var d = kagentDesktops[1]; if (d) { w.desktop = d; }"), "{mv}");
        assert!(mv.starts_with("var kagentDesktops = [];"), "{mv}");
    }
}
