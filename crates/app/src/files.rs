//! Reading and writing files on disk. A project is a folder: with the File
//! System Access API (Chromium) it is opened for reading and writing, and
//! elsewhere a folder upload gives a read-only copy whose saves are downloads.
//! A file that belongs to no folder is saved with a save picker or a download.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use js_sys::{Array, Promise, Reflect, Uint8Array};
use leptos::prelude::{document, set_timeout, window};
use pyde_js::{field, flag};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    Blob, BlobPropertyBag, File, FileSystemDirectoryHandle, FileSystemFileHandle,
    FileSystemGetDirectoryOptions, FileSystemGetFileOptions, FileSystemHandle,
    FileSystemHandleKind, FileSystemWritableFileStream, HtmlAnchorElement, HtmlInputElement, Url,
};

/// A folder bigger than this is cut short, to keep opening it quick.
const MAX_ENTRIES: usize = 10_000;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(catch, js_namespace = window, js_name = showDirectoryPicker)]
    async fn show_directory_picker(options: JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(catch, js_namespace = window, js_name = showSaveFilePicker)]
    async fn show_save_file_picker(options: JsValue) -> Result<JsValue, JsValue>;
}

#[wasm_bindgen(module = "/js/memory.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = remember)]
    async fn js_remember(key: &str, value: JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(catch, js_name = recall)]
    async fn js_recall(key: &str) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(catch, js_name = permission)]
    async fn js_permission(
        handle: &FileSystemDirectoryHandle,
        ask: bool,
    ) -> Result<JsValue, JsValue>;
}

/// What is kept between visits: the open folder and the file open in it.
pub const REMEMBERED_FOLDER: &str = "folder";
pub const REMEMBERED_FILE: &str = "file";

/// Keeps `value` for the next visit; `null` forgets it. Failing to is harmless,
/// so errors are ignored.
pub async fn remember(key: &str, value: JsValue) {
    let _ = js_remember(key, value).await;
}

pub async fn recall(key: &str) -> Option<JsValue> {
    js_recall(key).await.ok().filter(|value| !value.is_null())
}

/// Whether Pyde may still read and write `root`: `"granted"`, `"prompt"` or
/// `"denied"`. With `ask`, the browser asks the user, which needs a click.
pub async fn permission(root: &FileSystemDirectoryHandle, ask: bool) -> String {
    js_permission(root, ask)
        .await
        .ok()
        .and_then(|state| state.as_string())
        .unwrap_or_else(|| "denied".to_string())
}

/// Where a file's bytes come from: a handle that can also be written, or, in
/// browsers without one, a copy taken when the folder was picked.
#[derive(Clone)]
pub enum Source {
    Handle(FileSystemFileHandle),
    Copy(File),
}

/// An opened folder. Paths are relative to it and use `/`.
pub struct Folder {
    pub name: String,
    /// `None` when the browser can't write to the folder.
    pub root: Option<FileSystemDirectoryHandle>,
    pub files: BTreeMap<String, Source>,
    pub dirs: BTreeSet<String>,
}

/// Folders that are never project files and can be huge.
fn skipped(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "__pycache__" | "node_modules" | "venv")
}

/// Asks for a folder and lists it. `Ok(None)` means the user cancelled.
pub async fn pick_folder() -> Result<Option<Folder>, String> {
    if !browser_has("showDirectoryPicker") {
        return Ok(pick_folder_with_input().await);
    }
    let options = js_sys::Object::new();
    pyde_js::set(&options, "mode", &"readwrite".into());
    let Some(picked) = cancellable(show_directory_picker(options.into())).await? else {
        return Ok(None);
    };
    scan(picked.unchecked_into()).await.map(Some)
}

/// Lists a folder again, to pick up changes made outside Pyde.
pub async fn scan(root: FileSystemDirectoryHandle) -> Result<Folder, String> {
    let mut folder = Folder {
        name: root.name(),
        root: Some(root.clone()),
        files: BTreeMap::new(),
        dirs: BTreeSet::new(),
    };
    let mut pending = vec![(root, String::new())];
    while let Some((dir, prefix)) = pending.pop() {
        let entries = dir.values();
        loop {
            let next = JsFuture::from(entries.next().map_err(describe)?)
                .await
                .map_err(describe)?;
            if flag(&next, "done") {
                break;
            }
            if folder.files.len() + folder.dirs.len() >= MAX_ENTRIES {
                return Ok(folder);
            }
            let handle: FileSystemHandle = field(&next, "value").unchecked_into();
            let name = handle.name();
            let path = format!("{prefix}{name}");
            if handle.kind() == FileSystemHandleKind::Directory {
                if !skipped(&name) {
                    folder.dirs.insert(path.clone());
                    pending.push((handle.unchecked_into(), format!("{path}/")));
                }
            } else {
                folder
                    .files
                    .insert(path, Source::Handle(handle.unchecked_into()));
            }
        }
    }
    Ok(folder)
}

/// The fallback for browsers without a folder picker: a folder upload.
async fn pick_folder_with_input() -> Option<Folder> {
    let input: HtmlInputElement = document().create_element("input").ok()?.unchecked_into();
    input.set_type("file");
    input.set_webkitdirectory(true);
    let picked = Promise::new(&mut |resolve, _| {
        let on_cancel = resolve.clone();
        let target = input.clone();
        let on_change = Closure::once_into_js(move || {
            let files = target.files().map_or(JsValue::NULL, Into::into);
            let _ = resolve.call1(&JsValue::NULL, &files);
        });
        let on_cancel = Closure::once_into_js(move || {
            let _ = on_cancel.call1(&JsValue::NULL, &JsValue::NULL);
        });
        input.set_onchange(Some(on_change.unchecked_ref()));
        input.set_oncancel(Some(on_cancel.unchecked_ref()));
    });
    input.click();
    let list: web_sys::FileList = JsFuture::from(picked).await.ok()?.dyn_into().ok()?;

    let mut folder = Folder {
        name: String::new(),
        root: None,
        files: BTreeMap::new(),
        dirs: BTreeSet::new(),
    };
    for file in (0..list.length()).filter_map(|i| list.get(i)) {
        // "Folder/sub/file.py": the first part is the folder that was picked.
        let full = field(&file, "webkitRelativePath").as_string()?;
        let mut parts: Vec<&str> = full.split('/').collect();
        if parts.len() < 2 || parts[1..parts.len() - 1].iter().any(|part| skipped(part)) {
            continue;
        }
        if folder.files.len() + folder.dirs.len() >= MAX_ENTRIES {
            break;
        }
        folder.name = parts.remove(0).to_string();
        for depth in 1..parts.len() {
            folder.dirs.insert(parts[..depth].join("/"));
        }
        folder.files.insert(parts.join("/"), Source::Copy(file));
    }
    Some(folder)
}

/// The file's text. Decoding is strict, as a lossy copy would corrupt a binary
/// file when saved.
pub async fn read_text(source: &Source, name: &str) -> Result<String, String> {
    let bytes = read_bytes(source).await?.to_vec();
    let text = String::from_utf8(bytes).map_err(|_| format!("{name} is not a UTF-8 text file"))?;
    Ok(match text.strip_prefix('\u{feff}') {
        Some(rest) => rest.to_string(),
        None => text,
    })
}

pub async fn read_bytes(source: &Source) -> Result<Uint8Array, String> {
    let file = file_of(source).await?;
    let buffer = JsFuture::from(file.array_buffer())
        .await
        .map_err(describe)?;
    Ok(Uint8Array::new(&buffer))
}

/// The file's size in bytes, without reading it.
pub async fn size(source: &Source) -> Result<f64, String> {
    Ok(file_of(source).await?.size())
}

async fn file_of(source: &Source) -> Result<File, String> {
    match source {
        Source::Copy(file) => Ok(file.clone()),
        Source::Handle(handle) => Ok(JsFuture::from(handle.get_file())
            .await
            .map_err(describe)?
            .unchecked_into()),
    }
}

pub async fn write(handle: &FileSystemFileHandle, text: &str) -> Result<(), String> {
    let writable: FileSystemWritableFileStream = JsFuture::from(handle.create_writable())
        .await
        .map_err(describe)?
        .unchecked_into();
    let written = writable.write_with_str(text).map_err(describe)?;
    JsFuture::from(written).await.map_err(describe)?;
    JsFuture::from(writable.close()).await.map_err(describe)?;
    Ok(())
}

/// Creates the file at `path` in `root`, and any folders on the way to it. An
/// existing file is left as it is.
pub async fn create(
    root: &FileSystemDirectoryHandle,
    path: &str,
) -> Result<FileSystemFileHandle, String> {
    let (dir, name) = parent(root, path, true).await?;
    let options = FileSystemGetFileOptions::new();
    options.set_create(true);
    Ok(
        JsFuture::from(dir.get_file_handle_with_options(name, &options))
            .await
            .map_err(describe)?
            .unchecked_into(),
    )
}

pub async fn remove(root: &FileSystemDirectoryHandle, path: &str) -> Result<(), String> {
    let (dir, name) = parent(root, path, false).await?;
    JsFuture::from(dir.remove_entry(name))
        .await
        .map_err(describe)?;
    Ok(())
}

/// The folder holding `path`, and the last part of `path`.
async fn parent<'a>(
    root: &FileSystemDirectoryHandle,
    path: &'a str,
    create: bool,
) -> Result<(FileSystemDirectoryHandle, &'a str), String> {
    let (dirs, name) = path.rsplit_once('/').unwrap_or(("", path));
    let mut dir = root.clone();
    let options = FileSystemGetDirectoryOptions::new();
    options.set_create(create);
    for part in dirs.split('/').filter(|part| !part.is_empty()) {
        dir = JsFuture::from(dir.get_directory_handle_with_options(part, &options))
            .await
            .map_err(describe)?
            .unchecked_into();
    }
    Ok((dir, name))
}

/// A file that is in no folder: asks where to save it, or offers it as a
/// download where the browser can't write files. Gives the handle it was
/// written to, if any; `Ok(None)` means the user cancelled.
pub async fn save_as(
    name: &str,
    text: &str,
) -> Result<Option<Option<FileSystemFileHandle>>, String> {
    if !browser_has("showSaveFilePicker") {
        download(name, text)?;
        return Ok(Some(None));
    }
    let options = js_sys::Object::new();
    pyde_js::set(&options, "suggestedName", &name.into());
    let Some(picked) = cancellable(show_save_file_picker(options.into())).await? else {
        return Ok(None);
    };
    let handle: FileSystemFileHandle = picked.unchecked_into();
    write(&handle, text).await?;
    Ok(Some(Some(handle)))
}

/// Offers `text` as a download named `name`.
pub fn download(name: &str, text: &str) -> Result<(), String> {
    let blob = text_blob(text)?;
    let url = Url::create_object_url_with_blob(&blob).map_err(describe)?;
    let link: HtmlAnchorElement = document()
        .create_element("a")
        .map_err(describe)?
        .unchecked_into();
    link.set_href(&url);
    link.set_download(name);
    link.click();
    set_timeout(
        move || {
            let _ = Url::revoke_object_url(&url);
        },
        Duration::from_secs(1),
    );
    Ok(())
}

/// An in-memory file holding `text`, to stand in for a saved copy.
pub fn text_file(name: &str, text: &str) -> Result<File, String> {
    let parts = Array::of1(&JsValue::from_str(text));
    File::new_with_str_sequence(&parts, name).map_err(describe)
}

fn text_blob(text: &str) -> Result<Blob, String> {
    let parts = Array::of1(&JsValue::from_str(text));
    let options = BlobPropertyBag::new();
    options.set_type("text/plain");
    Blob::new_with_str_sequence_and_options(&parts, &options).map_err(describe)
}

fn browser_has(api: &str) -> bool {
    Reflect::get(&window(), &JsValue::from_str(api)).is_ok_and(|value| value.is_function())
}

/// A cancelled picker gives `Ok(None)` rather than an error.
async fn cancellable(
    picker: impl Future<Output = Result<JsValue, JsValue>>,
) -> Result<Option<JsValue>, String> {
    match picker.await {
        Ok(picked) => Ok(Some(picked)),
        Err(error) if field(&error, "name").as_string().as_deref() == Some("AbortError") => {
            Ok(None)
        }
        Err(error) => Err(describe(error)),
    }
}

fn describe(error: JsValue) -> String {
    match error.dyn_into::<js_sys::Error>() {
        Ok(error) => String::from(error.message()),
        Err(other) => format!("{other:?}"),
    }
}
