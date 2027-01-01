//! The confinement of a destructive call to the project folder of its conversation, the
//! extra allowance of full control (full-control.md section 2.1): a destructive shell
//! command or file write that touches nothing outside the project runs without a card
//! when the mode is `full`. Pure and tested; the paths are resolved with the machinery
//! of `agent/hooks/protect.rs`.

mod inside;

pub use inside::command_inside;

use std::path::{Path, PathBuf};

use crate::agent::hooks::protect;
use crate::protocol::ToolCall;

/// The card of a call that asks in every mode, `full` included (`full_asks`), before an override `allow` and any remembered rule: a
/// plain card (coders.md section 7.3, tools.md section 5). Checked before the destructive check, so the card names what asks every
/// time (an install) and no step that relaxes a destructive call (section 2.1 of full-control.md) can take it (security review 1 of
/// #309).
pub(super) fn asks_every_time(call: &crate::tool::CallAssessment) -> Option<String> {
    if !call.full_asks {
        return None;
    }
    let mut reason = call.ask_reason.clone().unwrap_or_else(|| "this coder run asks every time: a resume of a conversation KAgent did not start or cannot place, or a run in your own checkout".into());
    if call.destructive {
        reason.push_str(&format!("; also: {}", call.danger.as_deref().unwrap_or("it can lose data or unsaved work")));
    }
    Some(reason)
}

/// A folder as written and as resolved now (the project path the session holds may name it through a link).
fn spellings(folder: &Path) -> Vec<PathBuf> {
    let mut out = vec![folder.to_path_buf()];
    out.extend(std::fs::canonicalize(folder).ok());
    out
}

/// Where `text` (a path or the prefix before a wildcard) points: through the links that exist now when any part of it resolves,
/// as written (`..` taken lexically) when nothing does. An empty text is the base folder itself.
fn forms_of(text: &str, base: &Path) -> Vec<PathBuf> {
    let mut forms = if text.is_empty() {
        spellings(base)
    } else {
        let text = if let Some(i) = text.find(['*', '?']) { &text[..i] } else { text };
        protect::forms(text, base)
    };
    // The resolved forms are where the write lands: a path typed through a link that leads into the project is inside, one that
    // leads out is not, whatever the typed form says.
    if forms.len() > 1 {
        forms.remove(0);
    }
    forms
}

/// Whether every form of `text` is under one of `folders`: a link inside that points outside is not inside (agents.md section 2b,
/// full-control.md section 3.1), a link outside that points inside is. KAgent's own files are never inside, whatever folder holds them
/// (section 2.1): this is the one place every arm of `confined` asks, so the question comes first here.
fn all_under(text: &str, base: &Path, folders: &[PathBuf]) -> bool {
    if protect::own_or_above(text, base) {
        return false;
    }
    forms_of(text, base).iter().all(|p| folders.iter().any(|f| p == f || p.starts_with(f)))
}

/// Whether `text` resolves inside `project`, as written and through the links that exist now.
fn inside(text: &str, base: &Path, project: &Path) -> bool {
    all_under(text, base, &spellings(project))
}

/// A redirect target: inside the project, or in the scratch folder (`/tmp`), where a
/// build leaves its log while it runs in the background. Anything else is not confined.
fn inside_or_scratch(text: &str, base: &Path, project: &Path) -> bool {
    let mut folders = spellings(project);
    folders.extend(spellings(Path::new("/tmp")));
    all_under(text, base, &folders)
}

/// Whether `path` is the project folder or under it. A relative path resolves against
/// the daemon, never against the project, so it is not inside.
pub fn path_inside(path: &str, project: &Path) -> bool {
    inside(path, Path::new("."), project)
}

/// Whether the destructive call is confined to the project folder of its conversation:
/// a shell command (`shell`) or a file write (`write_file`, `edit_file`, `write`) that
/// touches nothing outside it (a shell redirect may also go to the scratch folder).
/// A file of KAgent's own is never inside, for a file tool and for a command (`all_under`).
/// A shell line that reads a credential, changes KAgent's own configuration or calls
/// its own API is never confined, whatever the mode: those guards are not a permission
/// the owner can give away (token-guard.md, hooks.md section 5).
pub fn confined(call: &ToolCall, project: &Path) -> bool {
    match call.name.as_str() {
        "shell" => {
            let command = call.input.get("command").and_then(|c| c.as_str()).unwrap_or_default();
            let cwd = call.input.get("cwd").and_then(|c| c.as_str());
            if protect::refusal(command, cwd).is_some() || protect::journal_command(command) || protect::protected_command(command, cwd) {
                return false;
            }
            command_inside(command, cwd, project)
        }
        "write_file" | "edit_file" | "write" => call.input.get("path").or_else(|| call.input.get("file_path")).and_then(|p| p.as_str()).is_some_and(|p| path_inside(p, project)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A project under a tempdir, and a path inside it.
    fn project() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("Schranz");
        std::fs::create_dir_all(project.join("build-linux")).unwrap();
        (dir, project)
    }

    #[test]
    fn paths_are_inside_or_not() {
        let (_d, project) = project();
        let p = project.to_string_lossy().to_string();
        assert!(path_inside(&format!("{p}/src/main.cpp"), &project));
        assert!(path_inside(&p, &project), "the folder itself");
        assert!(!path_inside(&format!("{p}/../other"), &project));
        assert!(!path_inside("/home/virus/other", &project));
        assert!(!path_inside("src/main.cpp", &project), "a relative path is not inside");
        assert!(!path_inside("", &project));
    }

    /// A link inside the project that points outside is not inside (full-control.md section 3.1, agents.md section 2b): every
    /// form of the path must be the project's, not only the one as written.
    #[test]
    fn a_link_inside_the_project_pointing_outside_is_not_inside() {
        let (dir, project) = project();
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("keep.bin"), [0u8, 159, 146, 150]).unwrap();
        std::os::unix::fs::symlink(outside.join("keep.bin"), project.join("keep.bin")).unwrap();
        std::os::unix::fs::symlink(&outside, project.join("out")).unwrap();
        let p = project.to_string_lossy().to_string();
        assert!(!path_inside(&format!("{p}/keep.bin"), &project), "a file link to outside");
        assert!(!path_inside(&format!("{p}/out/new.txt"), &project), "a folder link to outside");
        assert!(!confined(&ToolCall { id: "c".into(), name: "write_file".into(), input: json!({"path": format!("{p}/keep.bin")}) }, &project));
        assert!(!command_inside("rm -rf out/*", Some(&p), &project), "a shell operand through the link");
        assert!(!command_inside("rm -rf *", Some(&format!("{p}/out")), &project), "a working folder through the link");
        assert!(path_inside(&format!("{p}/build-linux/x.o"), &project), "a plain path inside stays inside");
    }

    /// The legitimate cases of the resolved forms: the project reached through a link, a path typed through a link that lands inside,
    /// `..` that comes back inside, and `write` naming its file with `file_path`.
    #[test]
    fn a_path_through_a_link_that_lands_inside_is_inside() {
        let (dir, project) = project();
        let real = std::fs::canonicalize(&project).unwrap();
        std::os::unix::fs::symlink(&real, dir.path().join("work")).unwrap();
        let link = dir.path().join("work");
        let l = link.to_string_lossy().to_string();
        let p = real.to_string_lossy().to_string();
        assert!(path_inside(&format!("{l}/build-linux/a.o"), &real), "typed through a link into the canonical project");
        assert!(path_inside(&format!("{p}/src/a.rs"), &link), "the project stored as a link");
        assert!(path_inside(&format!("{l}/build-linux/x.o"), &link), "both through the link");
        assert!(path_inside(&format!("{}/other/../Schranz/a.rs", dir.path().display()), &project), "`..` that comes back inside");
        assert!(command_inside("rm -rf *", Some(&format!("{l}/build-linux")), &real), "a working folder through a link into it");
        assert!(confined(&ToolCall { id: "c".into(), name: "write".into(), input: json!({"file_path": format!("{p}/x")}) }, &real), "write with file_path");
        assert!(!confined(&ToolCall { id: "c".into(), name: "write".into(), input: json!({"file_path": "/etc/hosts"}) }, &real));
    }

    #[test]
    fn commands_are_confined_or_not() {
        let (_d, project) = project();
        let p = project.to_string_lossy().to_string();
        let build = format!("{p}/build-linux");
        // The exact shape of the VST session's build step: a cd into the build folder, then rm and cmake.
        assert!(command_inside(&format!("cd {build} && rm -rf * && cmake .."), None, &project));
        assert!(command_inside("rm -rf *", Some(&build), &project));
        assert!(command_inside("rm -rf ./build-linux/*", Some(&p), &project));
        assert!(command_inside("make -j4 && ./build/app", Some(&build), &project), "a build and running the built app");
        assert!(command_inside("sed -i 's/a/b/' src/main.cpp", Some(&p), &project));
        assert!(command_inside("find . -name '*.o' -delete", Some(&build), &project));
        assert!(command_inside("echo done > log.txt", Some(&build), &project));
        assert!(command_inside("echo done > /tmp/x", Some(&build), &project), "a log in the scratch folder");
        assert!(command_inside("rm -rf * > /tmp/log", Some(&build), &project));
        assert!(command_inside(&format!("cd {p} && nice -n 19 ionice -c3 cmake -S . -B build -G Ninja -DCMAKE_BUILD_TYPE=Release > /tmp/schranz-m1a-cfg.log 2>&1 &"), None, &project), "the M1a build step");
        assert!(command_inside(&format!("nice -n 19 ionice -c3 cmake -S {p} -B {build} -G Ninja -DCMAKE_BUILD_TYPE=Release > /tmp/schranz-m1a-cfg.log 2>&1 &\necho \"started: $!\""), None, &project), "the M1a retry build step");
        assert!(command_inside(&format!("cat > {p}/Source/DSP/KickVoice.h << 'HEADER'\n#pragma once\n#include <cmath>\nif (x > y) {{}}\nHEADER\n"), None, &project), "a heredoc write in the project");
        assert!(command_inside(&format!("cd {p} && cat > Source/PluginProcessor.cpp <<'EOF'\n#include \"PluginProcessor.h\"\nEOF\n"), None, &project), "the relative-path heredoc write");
        assert!(command_inside("git reset --hard", Some(&p), &project), "git work of the project");
        assert!(command_inside("mv old new", Some(&build), &project));
        assert!(command_inside(&format!("cd {build} && cd .. && rm -rf *"), None, &project), "deleting the project itself is the accepted risk of D1");
        // Escapes:
        assert!(!command_inside("rm -rf ~", None, &project));
        assert!(!command_inside("cd /home/virus && rm -rf *", None, &project));
        assert!(!command_inside(&format!("cd {build} && cd ../.. && rm -rf *"), None, &project), "deleting above the project");
        assert!(!command_inside("rm -rf /tmp/x", Some(&build), &project));
        assert!(!command_inside(&format!("cp /etc/passwd {build}"), Some(&build), &project));
        assert!(!command_inside("echo done > /etc/x", Some(&build), &project), "a redirect outside the project and the scratch folder");
        assert!(!command_inside("sudo rm -rf *", Some(&build), &project));
        assert!(!command_inside("kill 123", Some(&build), &project));
        assert!(!command_inside("reboot", Some(&build), &project));
        assert!(!command_inside("apt remove vim", Some(&build), &project));
        assert!(!command_inside("dd if=/dev/zero of=img.bin", Some(&build), &project));
        assert!(!command_inside("rm -rf *", None, &project), "the working folder is not the project");
        assert!(!command_inside("git reset --hard", None, &project));
    }

    #[test]
    fn only_shell_and_the_file_tools_are_confined() {
        let (_d, project) = project();
        let p = project.to_string_lossy().to_string();
        assert!(confined(&ToolCall { id: "c".into(), name: "shell".into(), input: json!({"command": "rm -rf *", "cwd": p}) }, &project));
        assert!(confined(&ToolCall { id: "c".into(), name: "write_file".into(), input: json!({"path": format!("{p}/x")}) }, &project));
        assert!(confined(&ToolCall { id: "c".into(), name: "write".into(), input: json!({"path": format!("{p}/x")}) }, &project));
        assert!(!confined(&ToolCall { id: "c".into(), name: "process_signal".into(), input: json!({"pid": 1}) }, &project));
        assert!(!confined(&ToolCall { id: "c".into(), name: "write_file".into(), input: json!({"path": "/etc/hosts"}) }, &project));
    }

    /// The guards of token-guard.md and hooks.md section 5 are never given away: a line
    /// that reads a credential or KAgent's own configuration is not confined, whatever
    /// the mode.
    #[test]
    fn a_credential_or_own_configuration_line_is_never_confined() {
        let (_d, project) = project();
        let p = project.to_string_lossy().to_string();
        let token = protect::dirs().0.join("token");
        let read_token = format!("cat {} > {p}/leak", token.display());
        assert!(!confined(&ToolCall { id: "c".into(), name: "shell".into(), input: json!({"command": read_token}) }, &project), "reading the API token is refused");
        let settings = protect::dirs().0.join("settings.json");
        let clobber = format!("echo x > {}", settings.display());
        assert!(!confined(&ToolCall { id: "c".into(), name: "shell".into(), input: json!({"command": clobber}) }, &project), "writing the settings is refused");
        assert!(!confined(&ToolCall { id: "c".into(), name: "shell".into(), input: json!({"command": "curl 127.0.0.1:7878"}) }, &project), "calling its own API is refused");
    }
}

#[cfg(test)]
#[path = "full/hidden_tests.rs"]
mod hidden_tests;
