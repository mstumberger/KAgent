//! Where the other tools keep their sessions (import.md section 1). Read only; `KAGENT_IMPORT_HOME` replaces the home folder for
//! these paths (the tests and the headless suites point it at fixtures).

use std::path::PathBuf;

use super::model::Source;

#[derive(Debug, Clone)]
pub struct Sources {
    /// The home folder the paths below are under (the MCP step reads `.claude.json` here).
    pub home: PathBuf,
    /// `<home>/.claude/projects`.
    pub claude: PathBuf,
    /// `<home>/.zcode/cli/db/db.sqlite`.
    pub zcode: PathBuf,
}

impl Sources {
    pub fn under(home: &std::path::Path) -> Self {
        Self { home: home.to_path_buf(), claude: home.join(".claude/projects"), zcode: home.join(".zcode/cli/db/db.sqlite") }
    }

    pub fn home() -> Self {
        let home = std::env::var_os("KAGENT_IMPORT_HOME").map(PathBuf::from).or_else(dirs::home_dir).unwrap_or_else(|| "/".into());
        Self::under(&home)
    }

    pub fn path(&self, source: Source) -> &PathBuf {
        match source {
            Source::Claude => &self.claude,
            Source::Zcode => &self.zcode,
        }
    }
}
