//! What this build says about itself (`build.rs`): `kagentd --version`, `kagent --version` and `buildCommit` of `GET /api/state` name
//! the commit it was made from and whether the tree was clean, so that `scripts/install.sh` can match programs and web files.

pub const COMMIT: &str = env!("KAGENT_COMMIT");
pub const TREE: &str = env!("KAGENT_TREE");

/// `<program> <version> commit <12 characters or unknown> <clean|dirty|unknown>`.
pub fn line(program: &str) -> String {
    format!("{program} {} commit {COMMIT} {TREE}", env!("CARGO_PKG_VERSION"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_line_names_the_commit_and_the_tree() {
        let l = line("kagentd");
        let re = regex::Regex::new(r"^kagentd \d+\.\d+\.\d+ commit ([0-9a-f]{12}|unknown) (clean|dirty|unknown)$").unwrap();
        assert!(re.is_match(&l), "{l}");
        assert_eq!(COMMIT.len(), if COMMIT == "unknown" { 7 } else { 12 });
    }
}
