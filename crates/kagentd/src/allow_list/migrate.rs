//! Carrying over today's Always rules of the shell tool, once (allow-list.md section 7): the old value backed up, each
//! two-word prefix made into an entry of EXACTLY those words (never "anything after them"), or listed as not carried over
//! with the reason; every shell rule leaves `settings.rules`; rules of other tools stay.

use kagent_core::allowlist::{literal_entry, Source, MAX_ENTRIES};
use kagent_core::permission::AllowRule;

use super::{now, AllowStore, Carried, Migration, NotCarried};

/// The old `settings.rules`, as they were before the carry-over.
pub const BACKUP: &str = "allow-list-rules-backup.json";

impl AllowStore {
    /// Run the carry-over when this store never ran it: the rules that stay in `settings.rules`, or `None` when nothing
    /// is to be done (it ran before). The backup of the old value is written first, and kept if it exists.
    pub fn migrate_once(&self, config: &std::path::Path, rules: &[AllowRule]) -> Result<Option<Vec<AllowRule>>, String> {
        if self.snapshot().migration.is_some() {
            return Ok(None);
        }
        let backup = config.join(BACKUP);
        if !backup.exists() {
            let bytes = serde_json::to_vec_pretty(&serde_json::json!({"at": now(), "rules": rules})).map_err(|e| e.to_string())?;
            kagent_core::atomic::write_with(&backup, &bytes, kagent_core::atomic::Options::PRIVATE).map_err(|e| format!("{}: {e}", backup.display()))?;
        }
        let stay: Vec<AllowRule> = rules.iter().filter(|r| r.tool != "shell").cloned().collect();
        self.change(|f| {
            let mut m = Migration { at: now(), carried: vec![], not_carried: vec![] };
            for r in rules.iter().filter(|r| r.tool == "shell") {
                let no = |reason: String| NotCarried { tool: r.tool.clone(), prefix: r.prefix.clone(), reason };
                match literal_entry(&r.prefix) {
                    Err(why) => m.not_carried.push(no(why)),
                    Ok(e) => match f.entries.iter().find(|x| x.same_rule(&e)) {
                        Some(same) => m.carried.push(Carried { prefix: r.prefix.clone(), entry: same.id.clone() }),
                        None if f.entries.len() >= MAX_ENTRIES => m.not_carried.push(no(format!("the list holds at most {MAX_ENTRIES} entries"))),
                        None => {
                            let e = Self::insert(f, e, Source::Migrated)?;
                            m.carried.push(Carried { prefix: r.prefix.clone(), entry: e.id });
                        }
                    },
                }
            }
            f.migration = Some(m);
            Ok(())
        })?;
        Ok(Some(stay))
    }
}
