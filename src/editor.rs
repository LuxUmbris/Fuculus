use crate::{config::Config, document::Document, lsp, render::Ui, terminal};

use gpui::{
    App, AppContext, Bounds, Context, Entity, KeyBinding, TaskExt, Window, WindowBounds,
    WindowDecorations, WindowOptions, px, size,
};
use gpui_component::input::{EditorState, InputEvent, TabSize};

use std::collections::VecDeque;
use std::path::PathBuf;

pub struct Editor {
    pub config: Config,
    pub lsp: lsp::Manager,
    pub ui: Ui,
    pub documents: VecDeque<Box<Document>>,
    pub active_document: Option<usize>,
}

impl Editor {
    pub fn new(_window: &mut Window, _cx: &mut App) -> Self {
        let config = match Config::load() {
            Ok(config) => config,
            Err(error) => {
                eprintln!("Failed to load config: {error}");
                Config::default()
            }
        };

        Self {
            config,
            lsp: lsp::Manager::default(),
            ui: Ui::default(),
            documents: VecDeque::new(),
            active_document: None,
        }
    }

    /// if the file has a tab switch to it
    pub fn activate(&mut self, path: &std::path::Path, cx: &mut Context<Self>) -> bool {
        let Some(index) = self
            .documents
            .iter()
            .position(|doc| doc.path.as_deref() == Some(path))
        else {
            return false;
        };
        self.active_document = Some(index);
        cx.notify();
        true
    }

    pub fn add_document(
        &mut self,
        path: PathBuf,
        contents: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor_state = Self::create_editor_state(
            contents,
            language_of(&path),
            self.config.tab_size,
            window,
            cx,
        );
        let mut document = Document::new(editor_state, path);
        document.disk = contents.to_string();
        self.apply_editor_settings(&document.editor_state, window, cx);
        self.documents.push_back(Box::new(document));
        self.active_document = Some(self.documents.len() - 1);
        cx.notify();
    }

    pub fn open_diff(
        &mut self,
        name: &str,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = PathBuf::from(format!("{name}.diff"));
        if let Some(index) = self
            .documents
            .iter()
            .position(|d| d.path.as_ref() == Some(&path))
        {
            self.documents.remove(index);
        }
        let state = Self::create_editor_state(text, "diff", self.config.tab_size, window, cx);
        let mut document = Document::unnamed(state);
        document.path = Some(path);
        document.saved = true;
        self.documents.push_back(Box::new(document));
        self.active_document = Some(self.documents.len() - 1);
        cx.notify();
    }

    pub fn reload_lsp(&mut self, cx: &mut Context<Self>) {
        self.lsp.reload();

        let root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

        let mut errors = Vec::new();

        for document in &self.documents {
            let Some(path) = document.path.as_ref() else {
                continue;
            };

            let text = document.editor_state.read(cx).value();

            if let Err(error) = self.lsp.sync(&root, path, &text) {
                errors.push(format!("{}: {error}", path.display()));
            }
        }

        self.ui.notice = if errors.is_empty() {
            "Language servers reloaded".into()
        } else {
            format!("LSP reload failed: {}", errors.join("; "))
        };

        cx.notify();
    }

    pub fn set_active_document(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.documents.len() {
            self.active_document = Some(index);
            cx.notify();
        }
    }

    pub fn close_document(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.documents.len() {
            return;
        }

        self.documents.remove(index);

        self.active_document = match self.active_document {
            Some(active) if active == index => {
                if self.documents.is_empty() {
                    None
                } else {
                    Some(index.min(self.documents.len() - 1))
                }
            }
            Some(active) if active > index => Some(active - 1),
            other => other,
        };

        cx.notify();
    }

    pub fn active_document(&self) -> Option<&Document> {
        self.active_document
            .and_then(|index| self.documents.get(index))
            .map(Box::as_ref)
    }

    fn create_editor_state(
        contents: &str,
        language: &'static str,
        tab_size: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorState> {
        let state = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(true)
                .searchable(true)
                .language(language)
                .tab_size(TabSize {
                    tab_size: tab_size as usize,
                    hard_tabs: false,
                })
                .default_value(contents.to_string())
        });
        cx.subscribe(
            &state,
            move |this: &mut Self, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    if state.read(cx).value().len() < 200_000 {
                        state.update(cx, |state, cx| state.set_highlighter(language, cx));
                    }
                    if let Some(document) =
                        this.documents.iter_mut().find(|d| d.editor_state == state)
                    {
                        document.saved = state.read(cx).value() == document.disk.as_str();
                        this.ui.edits += 1;
                        cx.notify();
                    }
                }
            },
        )
        .detach();
        state
    }

    pub fn new_window(&mut self, cx: &mut Context<Self>) {
        self.new_window_with(Vec::new(), cx);
    }

    /// Closes this window and opens a fresh one with the same files.
    pub fn reload_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // With unsaved changes, the first try only warns.
        if !self.may_close(cx) {
            return;
        }
        let files = self.documents.iter().filter_map(|d| d.path.clone()).filter(|p| p.is_file()).collect();
        self.new_window_with(files, cx);
        window.remove_window();
    }

    fn new_window_with(&mut self, files: Vec<PathBuf>, cx: &mut Context<Self>) {
        let bounds = Bounds::centered(None, size(px(1920.0), px(1080.0)), cx);

        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(520.0), px(320.0))),
                window_decorations: Some(WindowDecorations::Client),
                titlebar: Some(gpui_component::TitleBar::title_bar_options()),
                ..Default::default()
            },
            move |window, cx| {
                cx.bind_keys([
                    KeyBinding::new("tab", terminal::SendTab, Some("Terminal")),
                    KeyBinding::new("shift-tab", terminal::SendBackTab, Some("Terminal")),
                ]);

                let editor = cx.new(|cx| Editor::new(window, cx));
                editor.update(cx, |editor, cx| {
                    editor.start(window, cx);
                    for file in files {
                        editor.open_file(file, window, cx);
                    }
                });

                cx.new(|cx| gpui_component::Root::new(editor, window, cx))
            },
        )
        .detach_and_log_err(cx);
    }

}

pub fn language_of(path: &std::path::Path) -> &'static str {
    if let Some(name) = crate::languages::name_for(path) {
        return name;
    }
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
    {
        "rs" => "rust",
        "ptn" => "patina",
        "py" | "pyi" => "python",
        "toml" => "toml",
        "json" => "json",
        "sh" | "bash" => "bash",
        "c" | "h" => "c",
        "cc" | "cpp" | "cxx" | "hpp" => "cpp",
        "diff" => "diff",
        _ => "text",
    }
}
