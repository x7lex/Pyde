//! The open folder: its files for the explorer, its Python sources for the type
//! checker, and its files for a run.

use std::collections::{BTreeMap, HashSet};

use js_sys::Array;
use leptos::{prelude::*, task::spawn_local};
use wasm_bindgen::JsValue;
use web_sys::FileSystemDirectoryHandle;

use crate::files::{self, Folder, Source};

/// Files bigger than this are left out of a run and of type checking.
const MAX_FILE_BYTES: f64 = 1024.0 * 1024.0;
/// A run copies at most this much of the folder into Python.
const MAX_RUN_BYTES: f64 = 32.0 * 1024.0 * 1024.0;

/// One row of the explorer.
#[derive(Clone, PartialEq)]
pub struct Entry {
    pub path: String,
    pub name: String,
    pub depth: usize,
    pub is_dir: bool,
}

#[derive(Clone, Copy)]
pub struct Project {
    /// The folder's name, or `None` when no folder is open.
    pub name: RwSignal<Option<String>>,
    /// Every file and folder, in the order the explorer lists them.
    pub entries: RwSignal<Vec<Entry>>,
    /// The folders whose contents the explorer shows.
    pub expanded: RwSignal<HashSet<String>>,
    /// Whether saves go back to the folder, rather than being downloads.
    pub writable: RwSignal<bool>,
    folder: StoredValue<Option<Folder>, LocalStorage>,
    /// The `.py` and `.pyi` files' text, by path, for the type checker.
    pub sources: StoredValue<BTreeMap<String, String>>,
    /// Changes whenever `sources` does.
    pub sources_version: RwSignal<u64>,
    /// A folder from the last visit that the browser wants a click before
    /// Pyde may use again: its name, and the folder.
    pub waiting: RwSignal<Option<String>>,
    waiting_root: StoredValue<Option<FileSystemDirectoryHandle>, LocalStorage>,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            name: RwSignal::new(None),
            entries: RwSignal::new(Vec::new()),
            expanded: RwSignal::new(HashSet::new()),
            writable: RwSignal::new(false),
            folder: StoredValue::new_local(None),
            sources: StoredValue::new(BTreeMap::new()),
            sources_version: RwSignal::new(0),
            waiting: RwSignal::new(None),
            waiting_root: StoredValue::new_local(None),
        }
    }
}

impl Project {
    pub fn is_open(&self) -> bool {
        self.name.with(Option::is_some)
    }

    pub fn source(&self, path: &str) -> Option<Source> {
        self.folder
            .with_value(|folder| folder.as_ref()?.files.get(path).cloned())
    }

    pub fn contains(&self, path: &str) -> bool {
        self.source(path).is_some()
    }

    /// Shows `folder`, replacing any folder open before.
    pub fn set_folder(&self, folder: Folder) {
        let root = folder.root.clone().map_or(JsValue::NULL, Into::into);
        spawn_local(async move { files::remember(files::REMEMBERED_FOLDER, root).await });
        self.forget_waiting();
        self.name.set(Some(folder.name.clone()));
        self.writable.set(folder.root.is_some());
        self.expanded.set(HashSet::new());
        self.folder.set_value(Some(folder));
        self.relist();
        self.load_sources();
    }

    pub fn close(&self) {
        spawn_local(async {
            files::remember(files::REMEMBERED_FOLDER, JsValue::NULL).await;
            files::remember(files::REMEMBERED_FILE, JsValue::NULL).await;
        });
        self.forget_waiting();
        self.folder.set_value(None);
        self.name.set(None);
        self.entries.set(Vec::new());
        self.sources.set_value(BTreeMap::new());
        self.sources_version.update(|v| *v += 1);
    }

    /// Offers to reopen `root`, which the browser wants a click for.
    pub fn wait_for_click(&self, root: FileSystemDirectoryHandle) {
        self.waiting.set(Some(root.name()));
        self.waiting_root.set_value(Some(root));
    }

    pub fn take_waiting(&self) -> Option<FileSystemDirectoryHandle> {
        self.waiting.set(None);
        self.waiting_root.try_update_value(Option::take).flatten()
    }

    fn forget_waiting(&self) {
        self.waiting.set(None);
        self.waiting_root.set_value(None);
    }

    /// Lists the folder again from disk. Failures go to `report`.
    pub fn refresh(self, report: impl Fn(String) + 'static) {
        let Some(root) = self.root() else { return };
        spawn_local(async move {
            match files::scan(root).await {
                Ok(folder) => {
                    self.folder.set_value(Some(folder));
                    self.relist();
                    self.load_sources();
                }
                Err(message) => report(format!("Could not read the folder: {message}")),
            }
        });
    }

    pub fn toggle(&self, dir: &str) {
        self.expanded.update(|open| {
            if !open.remove(dir) {
                open.insert(dir.to_string());
            }
        });
    }

    /// Makes `path` visible in the explorer by opening the folders above it.
    pub fn reveal(&self, path: &str) {
        self.expanded.update(|open| {
            let mut end = 0;
            while let Some(slash) = path[end..].find('/') {
                end += slash;
                open.insert(path[..end].to_string());
                end += 1;
            }
        });
    }

    pub fn root(&self) -> Option<FileSystemDirectoryHandle> {
        self.folder
            .with_value(|folder| folder.as_ref()?.root.clone())
    }

    /// Records that `path` now holds `text` and comes from `source`, adding it to
    /// the explorer if it is new.
    pub fn file_saved(&self, path: &str, source: Source, text: &str) {
        let added = self
            .folder
            .try_update_value(|folder| {
                let folder = folder.as_mut()?;
                let mut end = 0;
                while let Some(slash) = path[end..].find('/') {
                    end += slash;
                    folder.dirs.insert(path[..end].to_string());
                    end += 1;
                }
                Some(folder.files.insert(path.to_string(), source).is_none())
            })
            .flatten();
        if added == Some(true) {
            self.relist();
        }
        if is_python(path) {
            self.sources
                .update_value(|sources| _ = sources.insert(path.to_string(), text.to_string()));
            self.sources_version.update(|v| *v += 1);
        }
    }

    pub fn file_removed(&self, path: &str) {
        self.folder.update_value(|folder| {
            if let Some(folder) = folder {
                folder.files.remove(path);
            }
        });
        self.relist();
        if self
            .sources
            .try_update_value(|sources| sources.remove(path).is_some())
            == Some(true)
        {
            self.sources_version.update(|v| *v += 1);
        }
    }

    /// The folder's files for a run, as `[path, bytes]` pairs, leaving out `skip`
    /// (the file being run, which the editor has newer text for) and big files.
    pub async fn run_files(&self, skip: &str) -> Array {
        let wanted: Vec<(String, Source)> = self.folder.with_value(|folder| {
            folder.as_ref().map_or_else(Vec::new, |folder| {
                folder
                    .files
                    .iter()
                    .filter(|(path, _)| *path != skip)
                    .map(|(path, source)| (path.clone(), source.clone()))
                    .collect()
            })
        });
        let pairs = Array::new();
        let mut total = 0.0;
        for (path, source) in wanted {
            let Ok(size) = files::size(&source).await else {
                continue;
            };
            if size > MAX_FILE_BYTES || total + size > MAX_RUN_BYTES {
                continue;
            }
            if let Ok(bytes) = files::read_bytes(&source).await {
                total += size;
                pairs.push(&Array::of2(&JsValue::from_str(&path), &bytes));
            }
        }
        pairs
    }

    /// Reads the Python files for the type checker.
    fn load_sources(&self) {
        let this = *self;
        let wanted: Vec<(String, Source)> = self.folder.with_value(|folder| {
            folder.as_ref().map_or_else(Vec::new, |folder| {
                folder
                    .files
                    .iter()
                    .filter(|(path, _)| is_python(path))
                    .map(|(path, source)| (path.clone(), source.clone()))
                    .collect()
            })
        });
        spawn_local(async move {
            let mut sources = BTreeMap::new();
            for (path, source) in wanted {
                if files::size(&source)
                    .await
                    .is_ok_and(|size| size <= MAX_FILE_BYTES)
                    && let Ok(text) = files::read_text(&source, &path).await
                {
                    sources.insert(path, text);
                }
            }
            this.sources.set_value(sources);
            this.sources_version.update(|v| *v += 1);
        });
    }

    /// Rebuilds the explorer's rows: each folder's subfolders first, then its
    /// files, both by name.
    fn relist(&self) {
        let mut entries: Vec<(Vec<(bool, String)>, Entry)> = self.folder.with_value(|folder| {
            let Some(folder) = folder else {
                return Vec::new();
            };
            let dirs = folder.dirs.iter().map(|path| (path, true));
            let files = folder.files.keys().map(|path| (path, false));
            dirs.chain(files)
                .map(|(path, is_dir)| {
                    let parts: Vec<&str> = path.split('/').collect();
                    let last = parts.len() - 1;
                    // Folders sort before files at every level.
                    let key = parts
                        .iter()
                        .enumerate()
                        .map(|(i, part)| (i == last && !is_dir, part.to_lowercase()))
                        .collect();
                    let entry = Entry {
                        path: path.clone(),
                        name: parts[last].to_string(),
                        depth: last,
                        is_dir,
                    };
                    (key, entry)
                })
                .collect()
        });
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        self.entries
            .set(entries.into_iter().map(|(_, entry)| entry).collect());
    }
}

fn is_python(path: &str) -> bool {
    path.ends_with(".py") || path.ends_with(".pyi")
}
