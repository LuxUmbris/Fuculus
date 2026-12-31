use gpui::prelude::*;
use gpui::*;
use gpui_component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_component::highlighter::{Diagnostic, DiagnosticSeverity, HighlightTheme};
use gpui_component::input::{
    Editor as CodeEditor, EditorState, Enter, IndentInline, Input, InputEvent, InputState,
    Position, TabSize,
};
use gpui_component::theme::{Theme as UiTheme, ThemeColor};

use crate::config::{Config, PRESETS, color, hex};
use crate::terminal::Terminal;
use crate::{editor::Editor, git};

#[path = "compare.rs"]
mod compare;
#[path = "extras.rs"]
mod extras;
#[path = "folder.rs"]
mod folder;
#[path = "guard.rs"]
mod guard;
#[path = "ide.rs"]
mod ide;
#[path = "perlang.rs"]
mod perlang;
#[path = "settings.rs"]
mod settings;
use extras::{DraggedTab, Row};

const COMMANDS: [&str; 18] = [
    "Open folder",
    "Git: compare side by side",
    "Export theme",
    "Import theme from open file",
    "Restart terminal",
    "Open config",
    "Toggle terminal panel",
    "Toggle sidebar",
    "Format document",
    "Toggle format on save",
    "Git: diff current file",
    "Save",
    "Set tab size: 2 spaces",
    "Set tab size: 4 spaces",
    "Set tab size: 8 spaces",
    "LSP: Restart language server",
    "Window: Reload window",
    "Window: Open new window",
];

use std::{path::PathBuf, sync::Arc, time::Duration};

#[derive(Clone, Copy, PartialEq, Default)]
pub enum View {
    #[default]
    Files,
    Settings,
}

type Slot = fn(&mut ThemeColor) -> &mut Hsla;
const SLOTS: [(&str, Slot); 6] = [
    ("Background", |c| &mut c.background),
    ("Text", |c| &mut c.foreground),
    ("Accent", |c| &mut c.accent),
    ("Primary", |c| &mut c.primary),
    ("Border", |c| &mut c.border),
    ("Line highlight", |c| &mut c.muted),
];

#[derive(Default)]
pub struct Ui {
    view: View,
    pub root: PathBuf,
    files: Vec<PathBuf>,
    changes: std::collections::BTreeMap<PathBuf, u32>,
    terminal: Option<Entity<Terminal>>,
    problems: bool,
    server: String,
    saved_config: String,
    panel: bool,
    drag: Option<bool>,
    pickers: Vec<Entity<ColorPickerState>>,
    code_pickers: Vec<(&'static str, Entity<ColorPickerState>)>,
    font: Option<Entity<InputState>>,
    size: Option<Entity<InputState>>,
    subscriptions: Vec<Subscription>,
    expanded: std::collections::HashSet<PathBuf>,
    hide_sidebar: bool,
    quick: Option<Entity<InputState>>,
    focus: Option<FocusHandle>,
    closing: Option<usize>,
    pub notice: String,
    shown: Vec<(usize, usize, String)>,
    shown_for: String,
    pub edits: u64,
    tree: Vec<Row>,
    menu: bool,
    scope: Option<String>,
    applied: String,
    standard_font: SharedString,
    marks: Vec<crate::minimap::Mark>,
    minimap_drag: std::rc::Rc<std::cell::Cell<bool>>,
    closed: Vec<PathBuf>,
    conflicts: std::collections::BTreeSet<PathBuf>,
    auto_edits: u64,
    idle: u32,
    hover: Option<(String, lsp_types::Position, Point<Pixels>)>,
    saving: usize,
    close_warned: Option<u64>,
    comparison: Option<(String, Arc<Vec<git::Pair>>)>,
    writing: Option<Task<Option<String>>>,
    preview: bool,
    selected: std::collections::BTreeSet<PathBuf>,
    file_menu: Option<Point<Pixels>>,
    prompt: Option<Entity<InputState>>,
    problem_files: std::collections::HashMap<PathBuf, u64>,
    secondary: bool,
    profile_name: Option<Entity<InputState>>,
    branch: String,
}

impl Editor {
    pub fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ui.root = std::env::current_dir().unwrap_or_default();
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(at) = this.update(cx, |this, _| this.ui.root.clone()) else {
                    break;
                };
                let root = at.clone();
                let (files, changes, branch) = cx
                    .background_executor()
                    .spawn(async move {
                        let files: Vec<PathBuf> = ignore::WalkBuilder::new(&at)
                            .sort_by_file_path(|a, b| a.cmp(b))
                            .hidden(false)
                            .filter_entry(|e| e.file_name() != ".git")
                            .build()
                            .flatten()
                            .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
                            .take(20_000)
                            .map(|e| e.into_path())
                            .collect();
                        let changes = git::changed(&at);
                        let mut files = files;
                        files.extend(
                            changes
                                .keys()
                                .filter(|p| p.starts_with(&at) && !p.exists())
                                .cloned(),
                        );
                        files.sort();
                        (files, changes, git::branch(&at))
                    })
                    .await;
                let alive = this.update(cx, |this, cx| {
                    if this.ui.root != root {
                        return;
                    }
                    let old = std::mem::take(&mut this.ui.tree);
                    let differs = this.ui.files != files
                        || this.ui.changes != changes
                        || this.ui.branch != branch;
                    this.ui.files = files;
                    this.ui.changes = changes;
                    this.ui.branch = branch;
                    this.rebuild_tree();
                    if differs || this.ui.tree != old {
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
                cx.background_executor().timer(Duration::from_secs(3)).await;
            }
        })
        .detach();

        self.ui.standard_font = gpui_component::theme::ActiveTheme::theme(&**cx)
            .mono_font_family
            .clone();
        for ((_, slot), key) in
            SLOTS
                .into_iter()
                .zip(["background", "text", "accent", "primary", "border", "line"])
        {
            let color = *slot(&mut self.config.theme.colors);
            let picker = cx.new(|cx| ColorPickerState::new(window, cx).default_value(color));
            let sub = cx.subscribe(
                &picker,
                move |this: &mut Self, _, event: &ColorPickerEvent, cx| {
                    let ColorPickerEvent::Change(Some(color)) = event else {
                        return;
                    };
                    if !this.own_color(key, *color) {
                        *slot(&mut this.config.theme.colors) = *color;
                        this.config.colors.insert(key.to_string(), hex(*color));
                    }
                    this.apply_theme(cx);
                    this.autosave(cx);
                },
            );
            self.ui.pickers.push(picker);
            self.ui.subscriptions.push(sub);
        }

        let font = self.config.font_family.clone().unwrap_or_default();
        let size = self.config.font_size.unwrap_or(14.0).to_string();
        for (value, is_font) in [(font, true), (size, false)] {
            let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
            let sub = cx.subscribe(
                &input,
                move |this: &mut Self, input, event: &InputEvent, cx| {
                    if !matches!(event, InputEvent::Change) {
                        return;
                    }
                    let text = input.read(cx).value().trim().to_string();
                    if this.own_font(&text, is_font) {
                    } else if is_font {
                        this.config.font_family = (!text.is_empty()).then_some(text);
                    } else if let Some(n) = text
                        .parse::<f32>()
                        .ok()
                        .filter(|n| (8.0..=40.0).contains(n))
                    {
                        this.config.font_size = Some(n);
                    }
                    this.apply_theme(cx);
                },
            );
            if is_font {
                self.ui.font = Some(input)
            } else {
                self.ui.size = Some(input)
            }
            self.ui.subscriptions.push(sub);
        }
        for name in [
            "gutter",
            "keyword",
            "type",
            "function",
            "variable",
            "string",
            "comment",
            "number",
            "enum",
            "constructor",
            "preproc",
            "boolean",
        ] {
            let fallback = if name == "gutter" {
                self.config.theme.colors.background
            } else {
                self.config.theme.colors.foreground
            };
            let initial = self
                .config
                .code_colors()
                .get(name)
                .and_then(|v| color(v))
                .unwrap_or(fallback);
            let picker = cx.new(|cx| ColorPickerState::new(window, cx).default_value(initial));
            let sub = cx.subscribe(
                &picker,
                move |this: &mut Self, _, event: &ColorPickerEvent, cx| {
                    if let ColorPickerEvent::Change(Some(value)) = event {
                        if !this.own_syntax(name, *value) {
                            this.config.syntax.insert(name.to_string(), hex(*value));
                        }
                        this.apply_theme(cx);
                        this.autosave(cx);
                    }
                },
            );
            self.ui.code_pickers.push((name, picker));
            self.ui.subscriptions.push(sub);
        }
        self.ui.profile_name =
            Some(cx.new(|cx| InputState::new(window, cx).placeholder("New profile name…")));
        self.apply_theme(cx);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.ui.focus = Some(focus);

        self.ui.saved_config = toml::to_string(&self.config).unwrap_or_default();
        if Config::path().is_ok_and(|p| !p.exists()) {
            if let Err(error) = self.config.save() {
                self.ui.notice = format!("Could not save config: {error}");
            }
        }

        let editor = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            editor
                .update(cx, |this, cx| this.may_close(cx))
                .unwrap_or(true)
        });
        self.watch_disk(window, cx);

        cx.spawn(async move |this, cx| {
            let mut last = String::new();
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                let alive = this.update(cx, |this, cx| {
                    this.refresh_diagnostics(&mut last, cx);
                    this.auto_save(cx);
                    this.follow_language(cx);
                    this.autosave(cx);
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn set_tab_size(&mut self, size: u8, cx: &mut Context<Self>) {
        self.config.tab_size = size;

        for document in &self.documents {
            document.editor_state.update(cx, |state, cx| {
                state.set_tab_size(
                    TabSize {
                        tab_size: size as usize,
                        hard_tabs: false,
                    },
                    cx,
                );
            });
        }

        self.ui.notice = format!("Tab size set to {size} spaces");

        if let Err(error) = self.config.save() {
            self.ui.notice = format!("Could not save tab size: {error}");
        } else {
            self.ui.saved_config = toml::to_string(&self.config).unwrap_or_default();
        }

        cx.notify();
    }

    fn autosave(&mut self, cx: &mut Context<Self>) {
        if self.ui.secondary {
            return;
        }
        self.config.stash();
        let now = match toml::to_string(&self.config) {
            Ok(now) => now,
            Err(error) => {
                self.ui.notice = format!("Could not save config: {error}");
                return cx.notify();
            }
        };
        if now != self.ui.saved_config {
            if let Err(error) = self.config.save() {
                self.ui.notice = format!("Could not save config: {error}");
                cx.notify();
            }
            self.ui.saved_config = now;
        }
    }

    fn refresh_diagnostics(&mut self, last: &mut String, cx: &mut Context<Self>) {
        let Some(document) = self.active_document() else {
            return;
        };
        let Some(path) = document.path.clone() else {
            return;
        };
        let state = document.editor_state.clone();
        let path = std::path::absolute(&path).unwrap_or(path);
        let key = format!("{}:{}", path.display(), self.ui.edits);
        if *last != key {
            self.show_hover(None, cx);
            let text = state.read(cx).value().to_string();
            let _ = self.lsp.sync(&self.ui.root, &path, &text);
            *last = key.clone();
        }
        let server = self.lsp.status(&self.ui.root, &path);
        if server != self.ui.server {
            self.ui.server = server;
            cx.notify();
        }
        let problems = self.lsp.problems();
        if problems != self.ui.problem_files {
            self.ui.problem_files = problems;
            cx.notify();
        }
        let found = self.lsp.diagnostics(&path);
        let marks: Vec<_> = found
            .iter()
            .map(|d| (d.line, d.end.0, d.severity))
            .collect();
        if marks != self.ui.marks {
            self.ui.marks = marks;
            cx.notify();
        }
        let now: Vec<_> = found
            .iter()
            .map(|d| (d.line, d.column, d.message.clone()))
            .collect();
        let id = format!("{:?}{key}", state.entity_id());
        if now == self.ui.shown && id == self.ui.shown_for {
            return;
        }
        self.ui.shown = now;
        self.ui.shown_for = id;
        cx.notify();
        state.update(cx, |state, cx| {
            let rope = state.text().clone();
            if let Some(set) = state.diagnostics_mut() {
                set.reset(&rope);
                for d in found {
                    let start = Position::new(d.line as u32, d.column as u32);
                    let end = Position::new(
                        d.end.0 as u32,
                        d.end
                            .1
                            .max(if d.end.0 == d.line { d.column + 1 } else { 0 })
                            as u32,
                    );
                    let severity = match d.severity {
                        1 => DiagnosticSeverity::Error,
                        2 => DiagnosticSeverity::Warning,
                        _ => DiagnosticSeverity::Info,
                    };
                    set.push(Diagnostic::new(start..end, d.message).with_severity(severity));
                }
                cx.notify();
            }
        });
    }

    fn apply_theme(&mut self, cx: &mut Context<Self>) {
        let theme = self.config.theme.clone();
        let base = if theme.colors.background.l > 0.5 {
            HighlightTheme::default_light()
        } else {
            HighlightTheme::default_dark()
        };
        let mut highlight = (*base).clone();
        let syntax = highlight.style.syntax.clone();
        highlight.style = theme.style.clone();
        let language = self.language();
        let look = self.look(language);
        self.ui.applied = language.to_string();
        let pick = |key: &str, fallback: Hsla| {
            look.colors
                .get(key)
                .and_then(|v| color(v))
                .unwrap_or(fallback)
        };
        let background = pick("background", theme.colors.background);
        let mut map = serde_json::to_value(&syntax).unwrap_or_default();
        for (name, value) in &look.syntax {
            map[name] = serde_json::json!({"color": value});
        }
        highlight.style.syntax = serde_json::from_value(map).unwrap_or(syntax);
        highlight.style.editor_background = Some(background);
        highlight.style.editor_foreground = Some(pick("text", theme.colors.foreground));
        highlight.style.editor_active_line = Some(pick("line", theme.colors.muted));
        highlight.style.editor_gutter_background = Some(
            look.syntax
                .get("gutter")
                .and_then(|v| color(v))
                .unwrap_or(background),
        );
        let font = look
            .font_family
            .clone()
            .map_or_else(|| self.ui.standard_font.clone(), SharedString::from);
        let size = look.font_size.unwrap_or(14.0);
        if let Some(terminal) = &self.ui.terminal {
            let (family, size) = (self.config.font_family.clone(), self.config.font_size);
            terminal.update(cx, |t, cx| {
                if let Some(family) = family {
                    t.font = family.into();
                }
                t.font_size = size.unwrap_or(14.0);
                cx.notify();
            });
        }
        let light = theme.colors.background.l > 0.5;
        highlight.style.status = base.style.status.clone();
        let library = if light {
            ThemeColor::light()
        } else {
            ThemeColor::dark()
        };
        let mut merged = serde_json::to_value(*library).unwrap_or_default();
        let unset = serde_json::to_value(Hsla::default()).unwrap_or_default();
        if let (Some(merged), Ok(serde_json::Value::Object(chosen))) =
            (merged.as_object_mut(), serde_json::to_value(theme.colors))
        {
            merged.extend(chosen.into_iter().filter(|(_, v)| *v != unset));
        }
        let mut colors: ThemeColor = serde_json::from_value(merged).unwrap_or(theme.colors);
        colors.popover = theme.colors.background;
        colors.popover_foreground = theme.colors.foreground;
        UiTheme::update(cx, |ui| {
            ui.colors = colors;
            ui.highlight_theme = Arc::new(highlight);
            ui.mono_font_family = font;
            ui.mono_font_size = px(size);
        });
        cx.notify();
    }

    fn row(&self, id: impl Into<ElementId>, label: String) -> Stateful<Div> {
        let hover = self.config.theme.colors.accent;
        div()
            .id(id)
            .px(px(10.0))
            .py(px(3.0))
            .text_size(px(13.0))
            .whitespace_nowrap()
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(label)
    }

    pub(crate) fn open_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_then(path, window, cx, |_, _, _| {});
    }

    pub(crate) fn open_then(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&Entity<EditorState>, &mut Window, &mut App) + 'static,
    ) {
        self.ui.comparison = None;
        let ready = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            if let Some(state) = this.active_document().map(|d| d.editor_state.clone()) {
                state.update(cx, |s, cx| s.focus(window, cx));
                then(&state, window, cx);
            }
            cx.notify();
        };
        if self.activate(&path, cx) {
            return ready(self, window, cx);
        }
        cx.spawn_in(window, async move |this, cx| {
            let file = path.clone();
            let contents = cx
                .background_executor()
                .spawn(async move { std::fs::read_to_string(file) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match contents {
                Ok(contents) => {
                    if !this.activate(&path, cx) {
                        this.add_document(path.clone(), &contents, window, cx);
                        if let Some(state) = this.active_document().map(|d| d.editor_state.clone())
                        {
                            crate::assist::attach(&state, path, cx);
                            cx.observe(&state, |_, _, cx| cx.notify()).detach();
                        }
                    }
                    ready(this, window, cx);
                }
                Err(error) => {
                    this.ui.notice = format!("Could not open file: {error}");
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn matches(&self, query: &str) -> Vec<PathBuf> {
        if let Some(line) = query.strip_prefix(':') {
            return line
                .trim()
                .parse::<u32>()
                .map(|n| vec![PathBuf::from(format!(">Go to line {n}"))])
                .unwrap_or_default();
        }
        if let Some(wanted) = query.strip_prefix('>') {
            let wanted = wanted.trim().to_lowercase();
            return COMMANDS
                .iter()
                .map(|c| c.to_string())
                .chain(self.extra_commands())
                .chain(
                    extras::extensions()
                        .into_iter()
                        .map(|e| format!("Ext: {}", e.name)),
                )
                .filter(|c| c.to_lowercase().contains(&wanted))
                .map(|c| PathBuf::from(format!(">{c}")))
                .collect();
        }
        let query = query.to_lowercase();
        let mut found: Vec<PathBuf> = self
            .ui
            .files
            .iter()
            .filter(|file| {
                let name = file
                    .strip_prefix(&self.ui.root)
                    .unwrap_or(file)
                    .to_string_lossy()
                    .to_lowercase();
                let mut chars = name.chars();
                query.chars().all(|q| chars.any(|c| c == q))
            })
            .cloned()
            .collect();
        found.sort_by_key(|p| p.as_os_str().len());
        found.truncate(12);
        found
    }

    fn quick_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Go to file…"));
        cx.subscribe_in(
            &input,
            window,
            |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    let query = input.read(cx).value().to_string();
                    if let Some(path) = this.matches(&query).into_iter().next() {
                        this.ui.quick = None;
                        this.choose(path, window, cx);
                    }
                }
                InputEvent::Change => cx.notify(),
                _ => {}
            },
        )
        .detach();
        input.update(cx, |input, cx| input.focus(window, cx));
        self.ui.quick = Some(input);
        cx.notify();
    }

    fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ui.panel = !self.ui.panel || self.ui.problems;
        self.ui.problems = false;
        if !self.ui.panel {
            if let Some(focus) = &self.ui.focus {
                focus.focus(window, cx);
            }
            return;
        }
        if self.ui.terminal.is_none() {
            let family = self.config.font_family.clone().map_or_else(
                || {
                    gpui_component::theme::ActiveTheme::theme(&**cx)
                        .mono_font_family
                        .clone()
                },
                SharedString::from,
            );
            let size = self.config.font_size.unwrap_or(14.0);
            let root = self.ui.root.clone();
            match Terminal::create(&root, family, size, cx) {
                Ok(terminal) => self.ui.terminal = Some(terminal),
                Err(error) => self.ui.notice = format!("Terminal: {error}"),
            }
        }
        if let Some(terminal) = &self.ui.terminal {
            terminal.read(cx).focus.clone().focus(window, cx);
        }
    }

    fn panel_header(&self, cx: &mut Context<Self>) -> Div {
        let colors = self.config.theme.colors;
        let tab = |name: &'static str, label: String, problems: bool| {
            self.row(name, label)
                .text_size(px(11.0))
                .border_b_2()
                .border_color(if self.ui.problems == problems {
                    colors.primary
                } else {
                    colors.background
                })
        };
        div()
            .flex()
            .flex_shrink_0()
            .px(px(4.0))
            .child(
                tab("term-tab", "TERMINAL".into(), false).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.ui.panel = false;
                        this.toggle_terminal(window, cx);
                        cx.notify();
                    },
                )),
            )
            .child(
                tab(
                    "problem-tab",
                    format!("PROBLEMS {}", self.ui.shown.len()),
                    true,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.ui.problems = true;
                    cx.notify();
                })),
            )
            .child(div().flex_1())
            .child(
                self.row("close-panel", "×".into())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.ui.panel = false;
                        cx.notify();
                    })),
            )
    }

    fn panel_body(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let body = div().id("panel-body").flex_1().min_h_0();
        if !self.ui.problems {
            return body.when_some(self.ui.terminal.clone(), |d, t| d.child(t));
        }
        body.overflow_y_scroll()
            .children(
                self.ui
                    .shown
                    .iter()
                    .enumerate()
                    .map(|(i, (line, column, message))| {
                        let (line, column) = (*line, *column);
                        let text = format!(
                            "{}:{}  {}",
                            line + 1,
                            column + 1,
                            message.lines().next().unwrap_or_default()
                        );
                        self.row(("problem", i), text).on_click(cx.listener(
                            move |this, _, window, cx| {
                                if let Some(state) =
                                    this.active_document().map(|d| d.editor_state.clone())
                                {
                                    state.update(cx, |s, cx| {
                                        s.set_cursor_position(
                                            Position::new(line as u32, column as u32),
                                            window,
                                            cx,
                                        );
                                        s.focus(window, cx);
                                    });
                                }
                            },
                        ))
                    }),
            )
    }

    fn choose(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(command) = path.to_str().and_then(|p| p.strip_prefix('>')) else {
            return self.open_file(path, window, cx);
        };
        if self.extra_command(command, window, cx) {
            return;
        }
        match command {
            "Open config" => {
                if let Ok(path) = Config::path() {
                    if !path.exists() {
                        let _ = self.config.save();
                    }
                    self.open_file(path, window, cx);
                }
            }
            "Toggle terminal panel" => self.toggle_terminal(window, cx),
            "Restart terminal" => {
                self.ui.terminal = None;
                self.ui.panel = false;
                self.toggle_terminal(window, cx);
            }
            "Toggle sidebar" => self.ui.hide_sidebar = !self.ui.hide_sidebar,
            "Toggle format on save" => {
                self.config.format_on_save = !self.config.format_on_save;
                self.ui.notice = format!("Format on save: {}", self.config.format_on_save);
                let _ = self.config.save();
            }
            "Format document" => self.format_then(false, window, cx),
            "Save" => self.save(window, cx),
            "Open folder" => self.open_folder(window, cx),
            "Git: compare side by side" => self.compare(cx),
            "Export theme" => self.export_theme(),
            "Import theme from open file" => self.import_theme(window, cx),
            name if name.starts_with("Ext: ") => self.run_extension(&name[5..], window, cx),
            "Git: diff current file" => {
                let Some(path) = self.active_document().and_then(|d| d.path.clone()) else {
                    return;
                };
                let Ok(repo) = git2::Repository::discover(&self.ui.root) else {
                    return;
                };
                let Some(name) = repo
                    .workdir()
                    .and_then(|w| path.strip_prefix(w).ok())
                    .map(|p| p.display().to_string())
                else {
                    return;
                };
                let root = self.ui.root.clone();
                cx.spawn_in(window, async move |this, cx| {
                    let (result, name) =
                        cx.background_executor()
                            .spawn(async move {
                                (git::diff(&root, &name).map_err(|e| e.to_string()), name)
                            })
                            .await;
                    let _ = this.update_in(cx, |this, window, cx| match result {
                        Ok(text) => this.open_diff(&name, &text, window, cx),
                        Err(error) => this.ui.notice = format!("Could not diff: {error}"),
                    });
                })
                .detach();
            }
            "Window: Open new window" => self.new_window(cx),
            "Window: Reload window" => self.reload_window(window, cx),
            "LSP: Restart language server" => self.reload_lsp(cx),
            "Set tab size: 2 spaces" => self.set_tab_size(2, cx),
            "Set tab size: 4 spaces" => self.set_tab_size(4, cx),
            "Set tab size: 8 spaces" => self.set_tab_size(8, cx),
            _ => {}
        }
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.active_document().and_then(|d| d.path.clone()) else {
            return;
        };
        self.tidy(window, cx);
        if self.config.format_on_save {
            self.format_then(true, window, cx);
        } else {
            self.write_document(path, cx);
        }
    }

    fn write_document(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(document) = self
            .documents
            .iter()
            .find(|d| d.path.as_ref() == Some(&path))
        else {
            return;
        };

        let state = document.editor_state.clone();
        let text = state.read(cx).value().to_string();
        let expected = document.disk.clone();

        let previous = self.ui.writing.take();

        self.ui.saving += 1;

        self.ui.writing = Some(cx.spawn(async move |this, cx| {
            let expected = match previous {
                Some(previous) => previous.await.unwrap_or(expected),
                None => expected,
            };

            let file = path.clone();
            let contents = text.clone();

            let (result, contents) = cx
                .background_executor()
                .spawn(async move {
                    let result = match std::fs::read_to_string(&file) {
                        Ok(now) if now != expected && now != contents => Ok(Some(now)),
                        _ => std::fs::write(&file, &contents).map(|_| None),
                    };

                    (result, contents)
                })
                .await;

            let mut written = None;

            let _ = this.update(cx, |this, cx| {
                this.ui.saving -= 1;

                match result {
                    Err(error) => {
                        this.ui.notice = format!("Could not save: {error}");
                    }
                    Ok(Some(now)) => {
                        this.ui.conflicts.insert(path.clone());
                        if let Some(document) =
                            this.documents.iter_mut().find(|d| d.editor_state == state)
                        {
                            document.disk = now;
                            document.saved = false;
                        }

                        this.ui.notice =
                            "Not saved: the file changed on disk. Save again to overwrite it."
                                .into();
                    }
                    Ok(None) => {
                        written = Some(contents);
                        this.saved(path, &state, &text, cx);
                    }
                }

                cx.notify();
            });

            written
        }));
    }

    fn saved(
        &mut self,
        path: PathBuf,
        state: &Entity<EditorState>,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        self.ui.conflicts.remove(&path);
        let now = state.read(cx).value();
        if let Some(document) = self.documents.iter_mut().find(|d| d.editor_state == *state) {
            document.disk = text.to_string();
            document.saved = now == text;
        }
        self.ui.notice = "Saved".into();
        if let Ok(full) = std::path::absolute(&path) {
            self.lsp.saved(&self.ui.root, &full);
        }
        if Some(&path) == Config::path().ok().as_ref() {
            match Config::load() {
                Ok(config) => {
                    self.config = config;
                    self.apply_theme(cx);
                }
                Err(error) => self.ui.notice = format!("Config error: {error}"),
            }
        }
    }

    fn run_extension(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(extension) = extras::extensions().into_iter().find(|e| e.name == name) else {
            return;
        };
        let document = self
            .active_document()
            .map(|d| (d.path.clone(), d.editor_state.clone()));
        let file = document
            .as_ref()
            .and_then(|d| d.0.as_ref())
            .map(|p| format!("\"{}\"", p.display()))
            .unwrap_or_default();
        let command = extension.command.replace("{file}", &file);
        if !extension.replace {
            if !self.ui.panel || self.ui.problems {
                self.toggle_terminal(window, cx);
            }
            if let Some(terminal) = &self.ui.terminal {
                terminal.update(cx, |t, _| t.send_line(&command));
            }
        } else if let Some((_, state)) = document {
            let text = state.read(cx).value().to_string();
            let (root, input, name) = (self.ui.root.clone(), text.clone(), name.to_string());
            cx.spawn_in(window, async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { crate::run::format(&command, &root, &input) })
                    .await;
                let _ = this.update_in(cx, |this, window, cx| match result {
                    Ok(new) if state.read(cx).value() == text.as_str() => {
                        state.update(cx, |s, cx| s.replace_all(new, window, cx))
                    }
                    Ok(_) => {
                        this.ui.notice = format!("{name}: skipped, the file changed meanwhile")
                    }
                    Err(error) => this.ui.notice = format!("{name}: {error}"),
                });
            })
            .detach();
        }
    }

    fn close_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        let dirty = self.documents.iter().nth(index).is_some_and(|d| !d.saved);
        if dirty && self.ui.closing != Some(index) {
            self.ui.closing = Some(index);
            self.ui.notice = "Unsaved changes: close again to discard them".into();
        } else {
            self.ui.closing = None;
            if let Some(path) = self
                .documents
                .iter()
                .nth(index)
                .and_then(|d| d.path.clone())
                .filter(|p| p.is_file())
            {
                self.ui.closed.push(path);
            }
            self.ui.notice.clear();
            self.close_document(index, cx);
        }
        cx.notify();
    }

    fn shortcut(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        if key == "escape" && self.ui.quick.take().is_some() {
            if let Some(focus) = &self.ui.focus {
                focus.focus(window, cx);
            }
        } else if key == "escape"
            && (self.ui.hover.take().is_some()
                || self.ui.prompt.take().is_some()
                || self.ui.file_menu.take().is_some()
                || self.ui.comparison.take().is_some())
        {
        } else if key == "f8" {
            self.next_problem(window, cx);
        } else if key == "f12" {
            self.go_to_definition(window, cx);
        } else if !(event.keystroke.modifiers.control || event.keystroke.modifiers.platform) {
            return;
        } else {
            let shift = event.keystroke.modifiers.shift;
            match key {
                "," => (self.ui.view, self.ui.hide_sidebar) = (View::Settings, false),
                "g" => self.palette(":", window, cx),
                "t" if shift => {
                    self.extra_command("File: Reopen closed tab", window, cx);
                }
                "tab" => self.step_tab(if shift { -1 } else { 1 }, window, cx),
                "pagedown" => self.step_tab(1, window, cx),
                "pageup" => self.step_tab(-1, window, cx),
                "s" => self.save(window, cx),
                "o" => self.open_folder(window, cx),
                "`" | "j" => self.toggle_terminal(window, cx),
                "p" => {
                    self.quick_open(window, cx);
                    if event.keystroke.modifiers.shift {
                        if let Some(input) = &self.ui.quick {
                            input.update(cx, |i, cx| i.set_value(">", window, cx));
                        }
                    }
                }
                "b" => self.ui.hide_sidebar = !self.ui.hide_sidebar,
                "w" => {
                    if let Some(index) = self.active_document {
                        self.close_tab(index, cx);
                    }
                }
                "=" | "+" | "-" => {
                    let step = if key == "-" { -1.0 } else { 1.0 };
                    let size = (self.config.font_size.unwrap_or(14.0) + step).clamp(8.0, 40.0);
                    self.config.font_size = Some(size);
                    if let Some(input) = &self.ui.size {
                        input.update(cx, |i, cx| i.set_value(size.to_string(), window, cx));
                    }
                    self.apply_theme(cx);
                }
                _ => return,
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn tree_row(&self, i: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let row = self.ui.tree[i].clone();
        let name = row
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let full = self.ui.root.join(&row.path);
        let changed = match self.ui.problem_files.get(&full) {
            Some(1) => Some(0xF14C4C),
            Some(_) => Some(0xE2A03F),
            None => self.ui.changes.get(&full).copied(),
        };
        let selected = self.ui.selected.contains(&row.path);
        let marked = self.config.theme.colors.accent;
        let target = row.path.clone();
        let gray = self.config.theme.colors.muted_foreground;
        self.row(("file", i), String::new())
            .w_full()
            .flex()
            .items_center()
            .gap(px(6.0))
            .pl(px(10.0 + row.depth as f32 * 14.0))
            .when(selected, |d| d.bg(marked))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    if !this.ui.selected.contains(&target) {
                        this.ui.selected = [target.clone()].into();
                    }
                    this.ui.file_menu = Some(event.position);
                    cx.notify();
                }),
            )
            .child(extras::badge(&row).when(row.ignored, |d| d.opacity(0.45)))
            .child(
                div()
                    .when(row.ignored, |d| d.text_color(gray))
                    .when_some(changed, |d, c| d.text_color(rgb(c)))
                    .child(name),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.modifiers().control || event.modifiers().platform {
                    if !this.ui.selected.remove(&row.path) {
                        this.ui.selected.insert(row.path.clone());
                    }
                    return cx.notify();
                }
                this.ui.selected = [row.path.clone()].into();
                if !row.dir {
                    this.open_file(this.ui.root.join(&row.path), window, cx);
                } else {
                    if !this.ui.expanded.remove(&row.path) {
                        this.ui.expanded.insert(row.path.clone());
                    }
                    this.rebuild_tree();
                }
                cx.notify();
            }))
    }

    fn sidebar(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let colors = self.config.theme.colors;
        let panel = div()
            .id("sidebar")
            .w(px(self.config.sidebar_width))
            .h_full()
            .flex_shrink_0()
            .overflow_y_scroll()
            .border_r_1()
            .border_color(colors.border)
            .py(px(6.0));
        match self.ui.view {
            View::Files => panel.overflow_hidden().child(
                uniform_list(
                    "tree",
                    self.ui.tree.len(),
                    cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                        range.map(|i| this.tree_row(i, cx)).collect::<Vec<_>>()
                    }),
                )
                .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
                .size_full(),
            ),
            View::Settings => {
                let panel = self.settings_panel(panel, cx);
                let mut names: Vec<String> = PRESETS.iter().map(|p| p.0.to_string()).collect();
                let custom: Vec<String> = self
                    .config
                    .profiles
                    .keys()
                    .filter(|k| !names.contains(k))
                    .cloned()
                    .collect();
                names.extend(custom);
                panel
                    .children(names.into_iter().enumerate().map(|(i, name)| {
                        let mark = if name == self.config.profile {
                            "● "
                        } else {
                            "○ "
                        };
                        self.row(("profile", i), format!("{mark}{name}"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.switch_profile(&name, window, cx)
                            }))
                    }))
                    .children(
                        self.ui
                            .profile_name
                            .as_ref()
                            .map(|input| div().px(px(10.0)).child(Input::new(input))),
                    )
                    .child(
                        self.row("new-profile", "+ Save as new profile".into())
                            .on_click(cx.listener(|this, _, window, cx| {
                                let Some(input) = this.ui.profile_name.clone() else {
                                    return;
                                };
                                let name = input.read(cx).value().trim().to_string();
                                if name.is_empty() || PRESETS.iter().any(|p| p.0 == name) {
                                    this.ui.notice = "Type a new profile name first".into();
                                    return cx.notify();
                                }
                                this.config.stash();
                                this.config.profile = name;
                                input.update(cx, |i, cx| i.set_value("", window, cx));
                                this.autosave(cx);
                                cx.notify();
                            })),
                    )
                    .children(
                        SLOTS
                            .iter()
                            .zip(&self.ui.pickers)
                            .map(|((name, _), picker)| {
                                div()
                                    .px(px(10.0))
                                    .py(px(3.0))
                                    .flex()
                                    .justify_between()
                                    .items_center()
                                    .child(*name)
                                    .child(ColorPicker::new(picker))
                            }),
                    )
                    .children(self.ui.code_pickers.iter().map(|(name, picker)| {
                        div()
                            .px(px(10.0))
                            .py(px(3.0))
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(match *name {
                                "enum" => "enum variant",
                                "preproc" => "macro",
                                other => other,
                            })
                            .child(ColorPicker::new(picker))
                    }))
                    .children(
                        [("Editor font", &self.ui.font), ("Font size", &self.ui.size)]
                            .into_iter()
                            .filter_map(|(name, input)| {
                                input.as_ref().map(|input| {
                                    div()
                                        .px(px(10.0))
                                        .py(px(4.0))
                                        .child(name)
                                        .child(Input::new(input))
                                })
                            }),
                    )
                    .child(
                        self.row("save-theme", "Save settings".to_string())
                            .on_click(cx.listener(|this, _, _, _| {
                                if let Err(error) = this.config.save() {
                                    eprintln!("Could not save settings: {error}");
                                }
                            })),
                    )
            }
        }
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.config.theme.colors;
        let activity = div()
            .w(px(64.0))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(colors.border)
            .children([("Files", View::Files), ("Settings", View::Settings)].map(
                |(name, view)| {
                    self.row(name, name.to_string())
                        .py(px(12.0))
                        .border_l_2()
                        .border_color(if self.ui.view == view {
                            colors.primary
                        } else {
                            colors.background
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.ui.view = view;
                            cx.notify();
                        }))
                },
            ));

        let tabs = div()
            .id("tabs")
            .w_full()
            .h(px(35.0))
            .flex()
            .overflow_x_scroll()
            .border_b_1()
            .border_color(colors.border)
            .children(self.documents.iter().enumerate().map(|(index, document)| {
                let name = document
                    .path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map_or("Untitled".into(), |n| n.to_string_lossy().into_owned());
                let dot = if document.saved { "" } else { " •" };
                self.row(("tab", index), format!("{name}{dot}"))
                    .on_drag(DraggedTab(index, name.clone()), |tab, _, _, cx| {
                        cx.new(|_| tab.clone())
                    })
                    .on_drop(cx.listener(move |this, tab: &DraggedTab, _, cx| {
                        if let Some(document) = this.documents.remove(tab.0) {
                            let target = index.min(this.documents.len());
                            this.documents.insert(target, document);
                            this.set_active_document(target, cx);
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _, _, cx| this.pop_out(index, cx)),
                    )
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .when(self.active_document == Some(index), |t| {
                        t.bg(colors.accent)
                            .border_t_2()
                            .border_color(colors.primary)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.ui.comparison = None;
                        this.set_active_document(index, cx);
                    }))
                    .child(div().id(("close", index)).child("×").on_click(cx.listener(
                        move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.close_tab(index, cx);
                        },
                    )))
            }));

        let body = div()
            .flex_1()
            .min_h_0()
            .when_some(self.active_document(), |this, document| {
                match &self.ui.comparison {
                    Some((name, rows)) => this.child(self.comparison_view(name, rows.clone(), cx)),
                    None => this.child(self.editor_body(document, cx)),
                }
            })
            .when(self.active_document.is_none(), |d| {
                d.flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(8.0))
                    .text_color(colors.muted_foreground)
                    .child(div().text_size(px(28.0)).child("Fuculus"))
                    .child("Ctrl/Cmd+O  Open folder    Ctrl/Cmd+P  Go to file")
                    .child("Ctrl/Cmd+S  Save    Ctrl/Cmd+W  Close tab    Ctrl/Cmd+F  Find")
                    .child("Ctrl/Cmd+B  Sidebar    Ctrl/Cmd + and −  Zoom")
            });
        let status = self.active_document().map_or(String::new(), |d| {
            let at = d.editor_state.read(cx).cursor_position();
            let language = d.path.as_deref().map_or("text", crate::editor::language_of);
            format!(
                "{}    {}    Ln {}, Col {}    {language}    {} problems",
                self.ui.server,
                self.ui.branch,
                at.line + 1,
                at.character + 1,
                self.ui.shown.len()
            )
        });
        let problem = self.ui.shown.first().map(|(line, _, message)| {
            format!(
                "Line {}: {}",
                line + 1,
                message.lines().next().unwrap_or_default()
            )
        });
        let notice = if self.ui.notice.is_empty() {
            problem.unwrap_or_default()
        } else {
            self.ui.notice.clone()
        };
        let quick = self.ui.quick.clone().map(|input| {
            let found = self.matches(&input.read(cx).value());
            div()
                .absolute()
                .top(px(40.0))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .id("quick")
                        .occlude()
                        .w(px(520.0))
                        .p(px(6.0))
                        .bg(colors.background)
                        .border_1()
                        .border_color(colors.primary)
                        .rounded(px(8.0))
                        .shadow_lg()
                        .child(Input::new(&input))
                        .children(found.into_iter().enumerate().map(|(i, path)| {
                            let name = path
                                .strip_prefix(&self.ui.root)
                                .unwrap_or(&path)
                                .display()
                                .to_string();
                            self.row(("quick", i), name).on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.ui.quick = None;
                                    this.choose(path.clone(), window, cx);
                                },
                            ))
                        })),
                )
        });

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(colors.background)
            .text_color(colors.foreground)
            .relative()
            .when_some(self.ui.focus.as_ref(), |d, focus| d.track_focus(focus))
            .on_key_down(cx.listener(Self::shortcut))
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                let open = this
                    .active_document()
                    .is_some_and(|d| d.editor_state.read(cx).completion_menu_state().open);
                if open {
                    cx.stop_propagation();
                    window.dispatch_action(
                        Box::new(Enter {
                            secondary: false,
                            shift: false,
                        }),
                        cx,
                    );
                }
            }))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                let y = f32::from(event.delta.pixel_delta(px(20.0)).y);
                if (event.modifiers.control || event.modifiers.platform) && y != 0.0 {
                    let size =
                        (this.config.font_size.unwrap_or(14.0) + y.signum()).clamp(8.0, 40.0);
                    this.config.font_size = Some(size);
                    if let Some(input) = &this.ui.size {
                        input.update(cx, |i, cx| i.set_value(size.to_string(), window, cx));
                    }
                    this.apply_theme(cx);
                }
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if let Some((_, _, anchor)) = &this.ui.hover {
                    let (x, y) = (event.position.x - anchor.x, event.position.y - anchor.y);
                    if x < px(-60.0) || x > px(540.0) || y < px(-40.0) || y > px(320.0) {
                        this.show_hover(None, cx);
                    }
                }
                let Some(sidebar) = this.ui.drag else { return };
                if !event.dragging() {
                    this.ui.drag = None;
                    let _ = this.config.save();
                } else if sidebar {
                    let x = if this.config.sidebar_right {
                        window.viewport_size().width - event.position.x
                    } else {
                        event.position.x
                    };
                    this.config.sidebar_width = (f32::from(x) - 64.0).clamp(150.0, 700.0);
                } else {
                    this.config.panel_height =
                        f32::from(window.viewport_size().height - event.position.y - px(22.0))
                            .clamp(80.0, 600.0);
                }
                cx.notify();
            }))
            .child(self.title_bar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .when(self.config.sidebar_right, |d| d.flex_row_reverse())
                    .child(activity)
                    .when(!self.ui.hide_sidebar, |d| {
                        d.child(
                            div()
                                .h_full()
                                .flex()
                                .flex_col()
                                .flex_shrink_0()
                                .child(
                                    div()
                                        .w(px(self.config.sidebar_width))
                                        .px(px(12.0))
                                        .py(px(8.0))
                                        .text_size(px(11.0))
                                        .text_color(colors.muted_foreground)
                                        .border_r_1()
                                        .border_color(colors.border)
                                        .child(match self.ui.view {
                                            View::Files => "EXPLORER",
                                            View::Settings => "SETTINGS",
                                        }),
                                )
                                .when(self.ui.view == View::Files, |d| {
                                    d.child(self.file_buttons(cx))
                                })
                                .child(div().flex_1().min_h_0().child(self.sidebar(cx))),
                        )
                    })
                    .when(!self.ui.hide_sidebar, |d| {
                        d.child(div().w(px(4.0)).h_full().cursor_col_resize().on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, _| this.ui.drag = Some(true)),
                        ))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .when(!self.config.panel_right, |d| d.flex_col())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .min_h_0()
                                    .flex()
                                    .flex_col()
                                    .child(tabs)
                                    .child(self.toolbar(cx))
                                    .child(body),
                            )
                            .when(self.ui.panel, |d| {
                                d.when(!self.config.panel_right, |d| {
                                    d.child(
                                        div()
                                            .h(px(4.0))
                                            .w_full()
                                            .border_t_1()
                                            .border_color(colors.border)
                                            .cursor_row_resize()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, _| {
                                                    this.ui.drag = Some(false)
                                                }),
                                            ),
                                    )
                                })
                                .child(
                                    div()
                                        .when(!self.config.panel_right, |d| {
                                            d.h(px(self.config.panel_height))
                                        })
                                        .when(self.config.panel_right, |d| {
                                            d.w(px(420.0))
                                                .h_full()
                                                .border_l_1()
                                                .border_color(colors.border)
                                        })
                                        .flex()
                                        .flex_col()
                                        .child(self.panel_header(cx))
                                        .child(self.panel_body(cx)),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .h(px(22.0))
                    .px(px(10.0))
                    .text_size(px(11.0))
                    .border_t_1()
                    .border_color(colors.border)
                    .text_color(colors.muted_foreground)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().overflow_hidden().whitespace_nowrap().child(notice))
                    .child(div().flex_shrink_0().child(status))
                    .child(
                        div()
                            .id("grip")
                            .px(px(4.0))
                            .cursor_nwse_resize()
                            .child("◢")
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.start_window_resize(ResizeEdge::BottomRight)
                            }),
                    ),
            )
            .children(quick)
            .when(self.ui.menu, |d| d.child(self.view_menu(cx)))
            .when_some(self.ui.hover.clone(), |d, hover| {
                d.child(self.hover_card(hover, cx))
            })
            .when_some(self.ui.file_menu, |d, at| d.child(self.file_menu(at, cx)))
            .children(self.ui.prompt.as_ref().map(|input| {
                div()
                    .absolute()
                    .top(px(60.0))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .occlude()
                            .w(px(420.0))
                            .p(px(6.0))
                            .bg(colors.background)
                            .border_1()
                            .border_color(colors.primary)
                            .rounded(px(8.0))
                            .child(Input::new(input)),
                    )
            }))
    }
}
