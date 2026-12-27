//! The file being edited: its text and name, and opening, saving and formatting it.

use leptos::{prelude::*, task::spawn_local};
use pyde_analysis::format;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{FileSystemDirectoryHandle, HtmlTextAreaElement};

use super::project::Project;
use crate::editing::indent::Edit;
use crate::editing::layout::utf16_to_byte;
use crate::editing::textarea;
use crate::files::{self, Source};

#[derive(Clone, Copy)]
pub struct Document {
    pub code: RwSignal<String>,
    /// The file's path in the open folder, or just its name when it is in none.
    pub name: RwSignal<String>,
    /// Whether the file is one of the open folder's.
    pub in_project: RwSignal<bool>,
    /// The text as last opened or saved, to tell whether there are unsaved changes.
    saved: RwSignal<String>,
    source: StoredValue<Option<Source>, LocalStorage>,
    /// The textarea always holds `\n`; a file that used `\r\n` gets it back on save.
    crlf: StoredValue<bool>,
    project: Project,
}

impl Document {
    pub fn new(starter: &str, project: Project) -> Self {
        Self {
            code: RwSignal::new(starter.to_string()),
            name: RwSignal::new("main.py".to_string()),
            in_project: RwSignal::new(false),
            saved: RwSignal::new(starter.to_string()),
            source: StoredValue::new_local(None),
            crlf: StoredValue::new(false),
            project,
        }
    }

    pub fn is_modified(&self) -> bool {
        self.code.get() != self.saved.get()
    }

    /// The last part of the name, which is what renaming changes.
    pub fn file_name(&self) -> String {
        let name = self.name.get_untracked();
        match name.rsplit_once('/') {
            Some((_, file)) => file.to_string(),
            None => name,
        }
    }

    /// Asks before unsaved changes are thrown away; `true` means go ahead.
    pub fn may_discard(&self, action: &str) -> bool {
        if self.code.get_untracked() == self.saved.get_untracked() {
            return true;
        }
        let question = format!(
            "Discard unsaved changes to {} and {action}?",
            self.file_name()
        );
        window().confirm_with_message(&question).unwrap_or(false)
    }

    /// Asks for a folder and shows it in the explorer. Its `main.py` is opened,
    /// unless the editor holds unsaved work that is in no folder. Failures go to
    /// `report`.
    pub fn open_folder(self, report: impl Fn(String) + Clone + 'static) {
        spawn_local(async move {
            let folder = match files::pick_folder().await {
                Ok(Some(folder)) => folder,
                Ok(None) => return,
                Err(message) => return report(format!("Could not open folder: {message}")),
            };
            let keep_scratch = !self.in_project.get_untracked()
                && self.code.get_untracked() != self.saved.get_untracked();
            if !keep_scratch && !self.may_discard(&format!("open {}", folder.name)) {
                return;
            }
            let has_main = folder.files.contains_key("main.py");
            self.project.set_folder(folder);
            if self.in_project.get_untracked() {
                self.detach();
            }
            if has_main && !keep_scratch {
                self.load("main.py", report).await;
            }
        });
    }

    /// Reopens the folder from the last visit, with the file that was open in
    /// it. If the browser wants a click first, the explorer offers one.
    pub fn restore(self, report: impl Fn(String) + Clone + 'static) {
        spawn_local(async move {
            let Some(root) = files::recall(files::REMEMBERED_FOLDER).await else {
                return;
            };
            let Ok(root) = root.dyn_into::<FileSystemDirectoryHandle>() else {
                return;
            };
            match files::permission(&root, false).await.as_str() {
                "granted" => self.resume(root, report).await,
                "prompt" => self.project.wait_for_click(root),
                _ => files::remember(files::REMEMBERED_FOLDER, JsValue::NULL).await,
            }
        });
    }

    /// Asks the browser for the folder from the last visit, and opens it.
    pub fn reopen(self, report: impl Fn(String) + Clone + 'static) {
        let Some(root) = self.project.take_waiting() else {
            return;
        };
        spawn_local(async move {
            if files::permission(&root, true).await == "granted" {
                self.resume(root, report).await;
            } else {
                self.project.wait_for_click(root);
            }
        });
    }

    async fn resume(self, root: FileSystemDirectoryHandle, report: impl Fn(String) + Clone) {
        let file = files::recall(files::REMEMBERED_FILE)
            .await
            .and_then(|file| file.as_string());
        let folder = match files::scan(root).await {
            Ok(folder) => folder,
            Err(message) => return report(format!("Could not reopen the folder: {message}")),
        };
        let path = file
            .filter(|path| folder.files.contains_key(path))
            .or_else(|| {
                folder
                    .files
                    .contains_key("main.py")
                    .then(|| "main.py".to_string())
            });
        let keep_scratch = self.code.get_untracked() != self.saved.get_untracked();
        self.project.set_folder(folder);
        if let Some(path) = path.filter(|_| !keep_scratch) {
            self.load(&path, report).await;
        }
    }

    /// Closes the folder, keeping the text in the editor as a file in none.
    pub fn close_folder(&self) {
        self.project.close();
        if self.in_project.get_untracked() {
            self.detach();
        }
    }

    /// Opens the folder's file at `path`. Failures go to `report`.
    pub fn open_path(self, path: String, report: impl Fn(String) + 'static) {
        if self.in_project.get_untracked() && self.name.get_untracked() == path {
            return;
        }
        if !self.may_discard(&format!("open {path}")) {
            return;
        }
        spawn_local(async move { self.load(&path, report).await });
    }

    /// Asks for a path in the folder, creates the file and opens it.
    pub fn new_file(self, report: impl Fn(String) + 'static) {
        let Some(root) = self.project.root() else {
            return;
        };
        let input = window()
            .prompt_with_message("New file (a path like utils.py or pkg/models.py):")
            .ok()
            .flatten();
        let Some(path) = input.map(|path| normalize_path(&path)) else {
            return;
        };
        let path = match path {
            Ok(path) => path,
            Err(message) => return report(message),
        };
        if self.project.contains(&path) {
            return self.open_path(path, report);
        }
        if !self.may_discard(&format!("create {path}")) {
            return;
        }
        spawn_local(async move {
            match files::create(&root, &path).await {
                Ok(handle) => {
                    self.project.file_saved(&path, Source::Handle(handle), "");
                    self.load(&path, report).await;
                }
                Err(message) => report(format!("Could not create {path}: {message}")),
            }
        });
    }

    async fn load(self, path: &str, report: impl Fn(String)) {
        let Some(source) = self.project.source(path) else {
            return report(format!("{path} is no longer in the folder"));
        };
        let original = match files::read_text(&source, path).await {
            Ok(text) => text,
            Err(message) => return report(format!("Could not open {path}: {message}")),
        };
        let text = original.replace("\r\n", "\n");
        self.crlf.set_value(text.len() != original.len());
        self.source.set_value(Some(source));
        self.project.reveal(path);
        self.in_project.set(true);
        self.name.set(path.to_string());
        files::remember(files::REMEMBERED_FILE, path.into()).await;
        self.saved.set(text.clone());
        self.code.set(text);
    }

    /// Leaves the text as it is, but as a file in no folder.
    fn detach(&self) {
        self.name.set(self.file_name());
        self.source.set_value(None);
        self.in_project.set(false);
    }

    /// Renames the file. In a folder the file on disk is renamed, with its last
    /// saved text; otherwise the next save asks where to put it. Failures go to
    /// `report`.
    pub fn rename(self, input: &str, report: impl Fn(String) + 'static) {
        let file_name = match normalize_name(input) {
            Ok(name) => name,
            Err(message) => return report(message),
        };
        if file_name == self.file_name() {
            return;
        }
        if !self.in_project.get_untracked() {
            self.source.set_value(None);
            self.name.set(file_name);
            return;
        }
        let Some(root) = self.project.root() else {
            return report("This browser can't rename files in a folder".to_string());
        };
        let old = self.name.get_untracked();
        let new = match old.rsplit_once('/') {
            Some((dir, _)) => format!("{dir}/{file_name}"),
            None => file_name,
        };
        if self.project.contains(&new) {
            return report(format!("{new} already exists"));
        }
        let text = self.saved.get_untracked();
        let on_disk = self.on_disk(&text);
        spawn_local(async move {
            let moved = async {
                let handle = files::create(&root, &new).await?;
                files::write(&handle, &on_disk).await?;
                files::remove(&root, &old).await?;
                Ok::<_, String>(handle)
            };
            match moved.await {
                Ok(handle) => {
                    self.project.file_removed(&old);
                    self.project
                        .file_saved(&new, Source::Handle(handle.clone()), &text);
                    if self.name.get_untracked() == old {
                        self.source.set_value(Some(Source::Handle(handle)));
                        self.name.set(new.clone());
                        files::remember(files::REMEMBERED_FILE, new.into()).await;
                    }
                }
                Err(message) => report(format!("Could not rename {old}: {message}")),
            }
        });
    }

    /// Writes the text back to its file. A file in no folder goes into the open
    /// folder if there is one, and otherwise asks where to go. Failures go to
    /// `report`.
    pub fn save(self, report: impl Fn(String) + 'static) {
        let text = self.code.get_untracked();
        let name = self.name.get_untracked();
        let on_disk = self.on_disk(&text);
        let source = self.source.get_value();
        let in_project = self.in_project.get_untracked();
        let root = self.project.root();
        // A file with nowhere to go yet goes into the open folder.
        let into_root = match &source {
            Some(Source::Handle(_)) => false,
            Some(Source::Copy(_)) => !in_project && root.is_some(),
            None => root.is_some(),
        };
        spawn_local(async move {
            let saved = match (source, in_project) {
                (Some(Source::Handle(handle)), _) => files::write(&handle, &on_disk)
                    .await
                    .map(|_| Some(Source::Handle(handle))),
                // A folder this browser can't write to: download, and remember
                // the saved text for when the file is opened again.
                (Some(Source::Copy(_)), true) => {
                    let file_name = name.rsplit('/').next().unwrap_or(&name);
                    files::download(file_name, &on_disk).and_then(|_| {
                        files::text_file(file_name, &on_disk).map(|file| Some(Source::Copy(file)))
                    })
                }
                _ => match root {
                    Some(root) => {
                        if self.project.contains(&name)
                            && !window()
                                .confirm_with_message(&format!("Replace {name} in the folder?"))
                                .unwrap_or(false)
                        {
                            return;
                        }
                        match files::create(&root, &name).await {
                            Ok(handle) => files::write(&handle, &on_disk)
                                .await
                                .map(|_| Some(Source::Handle(handle))),
                            Err(message) => Err(message),
                        }
                    }
                    None => match files::save_as(&name, &on_disk).await {
                        Ok(Some(handle)) => Ok(handle.map(Source::Handle)),
                        Ok(None) => return,
                        Err(message) => Err(message),
                    },
                },
            };
            let source = match saved {
                Ok(source) => source,
                Err(message) => return report(format!("Could not save {name}: {message}")),
            };
            if (in_project || into_root)
                && let Some(source) = &source
            {
                self.project.file_saved(&name, source.clone(), &text);
                self.in_project.set(true);
            }
            if self.name.get_untracked() == name {
                self.source.set_value(source);
                self.saved.set(text);
            }
        });
    }

    fn on_disk(&self, text: &str) -> String {
        if self.crlf.get_value() {
            text.replace('\n', "\r\n")
        } else {
            text.to_string()
        }
    }

    /// Formats the whole file with Ruff's defaults, keeping the caret on its
    /// token and the view where it was. Returns a note when there is nothing to
    /// change, or why it couldn't.
    pub fn format(&self, area: &HtmlTextAreaElement) -> Option<String> {
        let text = area.value();
        let formatted = match format::format(&text) {
            Ok(formatted) => formatted,
            Err(message) => return Some(format!("Can't format: {message}")),
        };
        if formatted.code == text {
            return Some("Already formatted".to_string());
        }
        let caret = area.selection_start().ok().flatten().unwrap_or(0) as usize;
        let caret = formatted.map_offset(utf16_to_byte(&text, caret));
        let (left, top) = (area.scroll_left(), area.scroll_top());

        let edit = Edit {
            start: 0,
            end: text.len(),
            insert: formatted.code,
            select: (caret, caret),
        };
        let _ = area.focus();
        let new_text = textarea::apply(area, &edit);
        if self.code.with_untracked(|current| *current != new_text) {
            self.code.set(new_text);
        }
        area.set_scroll_left(left);
        area.set_scroll_top(top);
        None
    }
}

/// A file name: plain, with `.py` added when it has no extension.
fn normalize_name(input: &str) -> Result<String, String> {
    let name = input.trim();
    if name.is_empty() {
        return Err("The file name can't be empty".to_string());
    }
    if name.contains(['/', '\\', '\0']) {
        return Err("The file name can't contain slashes".to_string());
    }
    if matches!(name, "." | "..") {
        return Err(format!("{name} is not a file name"));
    }
    if name.contains('.') {
        Ok(name.to_string())
    } else {
        Ok(format!("{name}.py"))
    }
}

/// A path in the folder, as `/`-separated file names.
fn normalize_path(input: &str) -> Result<String, String> {
    let parts: Vec<&str> = input
        .trim()
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .collect();
    let Some((last, dirs)) = parts.split_last() else {
        return Err("The file name can't be empty".to_string());
    };
    if dirs.iter().any(|dir| matches!(*dir, "." | "..")) {
        return Err("The path must stay inside the folder".to_string());
    }
    let mut path: Vec<String> = dirs.iter().map(|dir| dir.to_string()).collect();
    path.push(normalize_name(last)?);
    Ok(path.join("/"))
}
