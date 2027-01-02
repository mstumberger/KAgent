//! Skills library (skills.md sections 1-4): `SKILL.md` files in the format Claude
//! Code, Codex and ZCode use, merged from several roots into one library. Its index
//! goes into the system prompt; `load_skill` returns a skill's body.
//!
//! - `frontmatter`: `parse` and `unfold_scalar`.
//! - `file`: writing a `SKILL.md`, new or changed.
//! - `files`: the files of a skill's folder as one hash.
//! - `library`: the roots, `SkillEntry`, `SkillLibrary` (scan, refresh, index).
//! - `tool`: the `load_skill` tool and the usage counter.
//! - `author`: the `skill_save` and `skill_delete` tools, and the checks of the API.
//! - `projects`: the project a skill was written in, and the guard of the project rules (skills.md section 13).

pub mod author;
pub mod file;
pub mod files;
pub mod frontmatter;
pub mod library;
pub mod projects;
pub mod tool;

pub use author::{plan_delete, plan_save, remove_skill, write_skill, DeletePlan, SavePlan};
pub use library::{INDEX_NAMES_ONLY, SkillEntry, SkillLibrary, SkillRoot, SkillSource};
pub use projects::{SkillGuard, SkillProjects};
pub use tool::{expand_dirs, LoadSkill, SkillCounter, SkillUsage};
