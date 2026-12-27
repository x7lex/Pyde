//! The open folder's files, beside the editor.

use leptos::prelude::*;

use crate::state::{Document, Entry, Project, Runner};

/// The folder as a tree: a folder row opens and closes it, a file row opens the
/// file. The buttons above make a file, read the folder again, and close it.
#[component]
pub fn Explorer(document: Document, project: Project, runner: Runner) -> impl IntoView {
    let report = move |message: String| runner.print_error(message);
    // Rows inside a closed folder are hidden.
    let visible = Memo::new(move |_| {
        let expanded = project.expanded.get();
        project.entries.with(|entries| {
            entries
                .iter()
                .filter(|entry| {
                    let mut end = 0;
                    while let Some(slash) = entry.path[end..].find('/') {
                        end += slash;
                        if !expanded.contains(&entry.path[..end]) {
                            return false;
                        }
                        end += 1;
                    }
                    true
                })
                .cloned()
                .collect::<Vec<Entry>>()
        })
    });

    let row = move |entry: Entry| {
        let Entry {
            path,
            name,
            depth,
            is_dir,
        } = entry;
        let indent = format!("--depth: {depth}");
        if is_dir {
            let is_open = {
                let path = path.clone();
                Signal::derive(move || project.expanded.with(|open| open.contains(&path)))
            };
            let label = format!("{name}/");
            view! {
                <li>
                    <button
                        class="explorer-row is-dir"
                        style=indent
                        title=path.clone()
                        aria-expanded=move || is_open.get().to_string()
                        on:click=move |_| project.toggle(&path)
                    >
                        <span class="explorer-arrow" aria-hidden="true">
                            {move || if is_open.get() { "▾" } else { "▸" }}
                        </span>
                        <span class="explorer-name">{label}</span>
                    </button>
                </li>
            }
            .into_any()
        } else {
            let is_current = {
                let path = path.clone();
                move || document.in_project.get() && document.name.with(|name| *name == path)
            };
            view! {
                <li>
                    <button
                        class="explorer-row"
                        class=("is-current", is_current)
                        style=indent
                        title=path.clone()
                        on:click=move |_| document.open_path(path.clone(), report)
                    >
                        <span class="explorer-arrow" aria-hidden="true"></span>
                        <span class="explorer-name">{name}</span>
                    </button>
                </li>
            }
            .into_any()
        }
    };

    view! {
        <nav class="explorer" aria-label="Files">
            <div class="explorer-header">
                <span class="explorer-title" title=move || project.name.get()>
                    {move || project.name.get()}
                </span>
                <Show when=move || project.writable.get()>
                    <button
                        class="explorer-action"
                        title="New file"
                        aria-label="New file"
                        on:click=move |_| document.new_file(report)
                    >
                        "+"
                    </button>
                    <button
                        class="explorer-action"
                        title="Read the folder again"
                        aria-label="Refresh"
                        on:click=move |_| project.refresh(report)
                    >
                        "↻"
                    </button>
                </Show>
                <button
                    class="explorer-action"
                    title="Close folder"
                    aria-label="Close folder"
                    on:click=move |_| document.close_folder()
                >
                    "×"
                </button>
            </div>
            <ul class="explorer-tree">
                <For each=move || visible.get() key=|entry| entry.path.clone() children=row />
            </ul>
        </nav>
    }
}
