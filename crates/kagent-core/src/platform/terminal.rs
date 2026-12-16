//! The owner's terminal (coders.md section 7.4): which terminal program, and its argument list to run one program in a folder. The
//! command is always a list of arguments handed to the terminal, never a composed shell string. The flags are those of each terminal's
//! `--help` (not checked on this machine: coders.md section 7.6).

use std::path::{Path, PathBuf};

use super::Desktop;

/// The terminals tried, in the order of a desktop.
pub fn candidates(desktop: Desktop) -> [&'static str; 3] {
    match desktop {
        Desktop::Gnome => ["gnome-terminal", "konsole", "xterm"],
        Desktop::Kde | Desktop::Other => ["konsole", "gnome-terminal", "xterm"],
    }
}

/// The first terminal `which` finds, and its arguments to run `command` in `folder`. `None`: no terminal is installed.
pub fn argv(desktop: Desktop, which: impl Fn(&str) -> Option<PathBuf>, folder: &Path, command: &[String]) -> Option<(&'static str, Vec<String>)> {
    let (name, path) = candidates(desktop).into_iter().find_map(|name| which(name).map(|p| (name, p)))?;
    let mut args = vec![path.display().to_string()];
    match name {
        "konsole" => args.extend(["--workdir".to_string(), folder.display().to_string(), "-e".to_string()]),
        "gnome-terminal" => args.extend([format!("--working-directory={}", folder.display()), "--".to_string()]),
        // xterm has no folder option: the process starts in the folder.
        _ => args.push("-e".to_string()),
    }
    args.extend(command.iter().cloned());
    Some((name, args))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd() -> Vec<String> {
        ["/usr/bin/claude", "--resume", "0199a213-81c0-7800-8aa1-bbab2a035a53"].map(String::from).to_vec()
    }

    #[test]
    fn each_terminal_gets_the_folder_and_the_command_as_separate_arguments() {
        let all = |name: &str| Some(PathBuf::from(format!("/usr/bin/{name}")));
        let folder = Path::new("/home/me/code/my app; rm -rf ~");
        let (name, kde) = argv(Desktop::Kde, all, folder, &cmd()).unwrap();
        assert_eq!(name, "konsole");
        assert_eq!(kde, ["/usr/bin/konsole", "--workdir", "/home/me/code/my app; rm -rf ~", "-e", "/usr/bin/claude", "--resume", "0199a213-81c0-7800-8aa1-bbab2a035a53"]);
        let (_, gnome) = argv(Desktop::Gnome, all, folder, &cmd()).unwrap();
        assert_eq!(gnome, ["/usr/bin/gnome-terminal", "--working-directory=/home/me/code/my app; rm -rf ~", "--", "/usr/bin/claude", "--resume", "0199a213-81c0-7800-8aa1-bbab2a035a53"]);
        let only_xterm = |name: &str| (name == "xterm").then(|| PathBuf::from("/usr/bin/xterm"));
        assert_eq!(argv(Desktop::Other, only_xterm, folder, &cmd()).unwrap().1, ["/usr/bin/xterm", "-e", "/usr/bin/claude", "--resume", "0199a213-81c0-7800-8aa1-bbab2a035a53"]);
        assert!(!kde.iter().any(|a| a == "-c" || a == "sh" || a == "bash"), "no shell");
        assert!(argv(Desktop::Kde, |_| None, folder, &cmd()).is_none(), "none installed");
    }
}
