//! The type-checking engine: owns the database and the file being edited.

mod check;
mod db;
mod docs;
mod hover;
mod signature;

use std::collections::BTreeMap;

use pyde_analysis::protocol::PackageFiles;
use ruff_db::files::File;
use ruff_db::system::{DbWithTestSystem as _, DbWithWritableSystem as _, SystemPathBuf};

use db::{SITE_PACKAGES, TyDb};

/// The checker for one file at a time: check it, then ask about it. The open
/// folder's other files are there to be imported.
pub struct TyEngine {
    db: TyDb,
    current_file: Option<File>,
    current_path: Option<SystemPathBuf>,
    /// The open folder's Python files as saved, by their path in the checker.
    project: BTreeMap<SystemPathBuf, String>,
}

impl Default for TyEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl TyEngine {
    pub fn new() -> Self {
        Self {
            db: TyDb::new(),
            current_file: None,
            current_path: None,
            project: BTreeMap::new(),
        }
    }

    /// Replaces the open folder's files with `files` (path to text). The file
    /// being checked keeps the editor's text. Call `check` again afterwards.
    pub fn set_project(&mut self, files: BTreeMap<String, String>) {
        let files: BTreeMap<SystemPathBuf, String> = files
            .into_iter()
            .filter(|(path, _)| !path.split('/').any(|part| part == ".." || part.is_empty()))
            .map(|(path, text)| (SystemPathBuf::from(format!("/{path}")), text))
            .collect();
        let old = std::mem::take(&mut self.project);
        for path in old.keys() {
            if !files.contains_key(path) && self.current_path.as_ref() != Some(path) {
                self.remove_file(path);
            }
        }
        for (path, text) in &files {
            if self.current_path.as_ref() != Some(path) && old.get(path) != Some(text) {
                let _ = self.db.write_file(path, text);
            }
        }
        self.project = files;
    }

    fn remove_file(&mut self, path: &SystemPathBuf) {
        let _ = self.db.test_system().memory_file_system().remove_file(path);
        File::sync_path(&mut self.db, path);
    }

    /// Makes installed packages importable. Call `check` again afterwards.
    pub fn add_packages(&mut self, packages: &[PackageFiles]) {
        for package in packages {
            for (path, text) in &package.files {
                if path.split('/').any(|part| part == ".." || part.is_empty()) {
                    continue;
                }
                let _ = self
                    .db
                    .write_file(SystemPathBuf::from(format!("{SITE_PACKAGES}/{path}")), text);
            }
        }
    }
}
