//! KAgent's folders of skills (`<config>/skills`, `<config>/skills-imported`): a file written there is an instruction for the agent, on at
//! once, as `POST /api/skills` saves one. They are not protected files (the owner lets the agent write them), but from a phone such a
//! write is signed (remote.md section 9.2, `CallAssessment::widens`). A program that writes by its own means (`python -c`) is not seen
//! here, as it is not seen by `protected_command`.

use std::path::{Path, PathBuf};

use super::change::changes_one;
use super::{dirs, forms, lexical, Protected};

fn folders() -> Protected {
    let config = dirs().0;
    let folders: Vec<PathBuf> = ["skills", "skills-imported"].iter().map(|f| lexical(&config.join(f))).collect();
    // The folders are named as files too, so that a folder above them counts (`cp -r x <config>`).
    Protected { files: folders.clone(), folders, credentials: Vec::new(), data: vec![PathBuf::from("/")], memory: PathBuf::from("/") }
}

/// Whether a file the file tools may write is in a folder of skills.
pub fn is_skill(path: &str) -> bool {
    let skills = folders();
    forms(path, Path::new(".")).iter().any(|p| skills.folders.iter().any(|f| p.starts_with(f)))
}

/// Whether a shell command line writes into a folder of skills.
pub fn skill_command(command: &str, cwd: Option<&str>) -> bool {
    changes_one(command, cwd, &folders())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_write_into_a_folder_of_skills_is_seen_and_a_read_is_not() {
        let config = dirs().0;
        let at = |rest: &str| config.join(rest).to_string_lossy().to_string();
        for path in [at("skills/new/SKILL.md"), at("skills-imported/a/SKILL.md"), at("x/../skills/new/SKILL.md")] {
            assert!(is_skill(&path), "{path}");
        }
        for path in [at("skills.md"), at("notes/a.md"), "/tmp/skills/new/SKILL.md".into()] {
            assert!(!is_skill(&path), "{path}");
        }
        let (skill, dir) = (at("skills/new/SKILL.md"), at("skills"));
        for command in [format!("echo x > {skill}"), format!("cp a.md {skill}"), format!("cd {dir} && tee new/SKILL.md"), format!("sed -i s/a/b/ {skill}"), format!("cp -r skills {}", config.display())] {
            assert!(skill_command(&command, None), "{command}");
        }
        for command in [format!("cat {skill}"), format!("ls {dir}"), "echo x > /tmp/a".to_string(), format!("cp {skill} /tmp/a")] {
            assert!(!skill_command(&command, None), "{command}");
        }
    }
}
