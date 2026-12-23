//! The records follow a moved file (models-folder.md section 8.1): `shards.json` (the row's path, size and time), `measured.json` and
//! `registered.json` (the key), `preset-ids.json` (the id stays with the file, so every setting that names it stays). Each change is
//! the same whether it runs once or again (recovery runs it again after a stop between the removal and the record).

use std::path::Path;

use super::super::LocalModels;

impl LocalModels {
    /// Every record that named `from` names `to`.
    pub(crate) fn move_records(&self, from: &Path, to: &Path) {
        self.move_checked(from, to);
        self.move_measured(from, to);
        self.move_preset_id(from, to);
        self.move_registered(from, to);
    }
}
