//! The left pane: the file name and actions above the editor.

use leptos::prelude::*;

use super::editor::Editor;
use super::explorer::Explorer;
use super::file_name::FileName;
use crate::state::{Checker, Document, Project, Runner, Status};

#[component]
pub fn EditorPane(
    document: Document,
    project: Project,
    checker: Checker,
    runner: Runner,
    status: Status,
    textarea_ref: NodeRef<leptos::html::Textarea>,
    lines_ref: NodeRef<leptos::html::Div>,
    on_open: Callback<()>,
    on_save: Callback<()>,
    on_format: Callback<()>,
) -> impl IntoView {
    let wrap = RwSignal::new(false);

    view! {
        <section class="pane">
            <header class="pane-header">
                <FileName document=document status=status />
                <div class="pane-actions">
                    <button
                        class="button"
                        title="Open a folder (Ctrl/Cmd+O)"
                        on:click=move |_| on_open.run(())
                    >
                        "Open"
                    </button>
                    <button class="button" on:click=move |_| on_save.run(())>
                        "Save"
                    </button>
                    <button
                        class="button"
                        title="Format with Ruff (Shift+Alt+F)"
                        on:click=move |_| on_format.run(())
                    >
                        "Format"
                    </button>
                    <button
                        class="button"
                        class=("is-active", move || wrap.get())
                        title="Wrap long lines"
                        aria-pressed=move || wrap.get().to_string()
                        on:click=move |_| wrap.update(|on| *on = !*on)
                    >
                        "Wrap"
                    </button>
                    <button
                        class="button"
                        class=("is-primary", move || !runner.running.get())
                        class=("is-danger", move || runner.running.get())
                        on:click=move |_| runner.toggle()
                    >
                        {move || if runner.running.get() { "Stop" } else { "Run" }}
                    </button>
                </div>
            </header>
            <div class="pane-body">
                <Show when=move || project.is_open()>
                    <Explorer document=document project=project runner=runner />
                </Show>
                {move || {
                    project
                        .waiting
                        .get()
                        .map(|name| {
                            let title = name.clone();
                            view! {
                                <nav class="explorer" aria-label="Files">
                                    <div class="explorer-header">
                                        <span class="explorer-title" title=title>
                                            {name}
                                        </span>
                                        <button
                                            class="explorer-action"
                                            title="Forget this folder"
                                            aria-label="Forget this folder"
                                            on:click=move |_| project.close()
                                        >
                                            "×"
                                        </button>
                                    </div>
                                    <button
                                        class="button explorer-reopen"
                                        on:click=move |_| {
                                            document.reopen(move |message| runner.print_error(message))
                                        }
                                    >
                                        "Reopen folder"
                                    </button>
                                </nav>
                            }
                        })
                }}
                <Editor
                    code=document.code
                    checker=checker
                    wrap=wrap
                    textarea_ref=textarea_ref
                    lines_ref=lines_ref
                />
            </div>
        </section>
    }
}
