//! Explorer tree, title bar menu, extra windows, profiles and extensions.
use super::*;
use gpui_component::TitleBar;

#[derive(Clone, PartialEq)]
pub struct Row {
    pub depth: usize,
    pub path: PathBuf,
    pub dir: bool,
    pub open: bool,
    pub ignored: bool,
}

#[derive(Clone)]
pub struct DraggedTab(pub usize, pub String);
impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.0))
            .py(px(4.0))
            .bg(rgb(0x333b47))
            .text_color(rgb(0xffffff))
            .child(self.1.clone())
    }
}

#[derive(serde::Deserialize)]
pub struct Extension {
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub replace: bool,
}

pub fn extensions() -> Vec<Extension> {
    let Some(dir) = Config::path()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("extensions")))
    else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "toml"))
        .filter_map(|e| toml::from_str(&std::fs::read_to_string(e.path()).ok()?).ok())
        .collect()
}

pub fn badge(row: &Row) -> Div {
    let extension = row
        .path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    let (label, color) = match extension {
        _ if row.dir => (if row.open { "▾" } else { "▸" }, 0),
        "rs" => ("Rs", 0xc96f45),
        "py" => ("Py", 0x3f7cb8),
        "toml" => ("T", 0x8a6d3b),
        "json" => ("{}", 0xb89b2e),
        "md" => ("M↓", 0x4a8fa8),
        "sh" | "bash" => ("$_", 0x4f8f55),
        "c" | "h" => ("C", 0x5b6fc4),
        "cpp" | "cc" | "hpp" => ("C+", 0x7a5bc4),
        "lock" => ("Lk", 0x6b7280),
        "html" | "css" | "js" | "ts" => ("<>", 0xb8693a),
        "png" | "jpg" | "svg" | "gif" => ("◧", 0x9a5b9a),
        _ => ("≡", 0x5f6775),
    };
    let base = div()
        .w(px(18.0))
        .h(px(15.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(9.0));
    if row.dir {
        base.child(label)
    } else {
        base.rounded(px(3.0))
            .bg(rgb(color))
            .text_color(rgb(0xffffff))
            .child(label)
    }
}

impl Editor {
    pub(super) fn rebuild_tree(&mut self) {
        let repo = git2::Repository::discover(&self.ui.root).ok();
        let mut rows = Vec::new();
        self.read_folder(&self.ui.root, 0, false, repo.as_ref(), &mut rows);
        self.ui.tree = rows;
    }

    /// reads only open folders
    fn read_folder(
        &self,
        folder: &std::path::Path,
        depth: usize,
        ignored: bool,
        repo: Option<&git2::Repository>,
        rows: &mut Vec<Row>,
    ) {
        let mut found: Vec<(bool, PathBuf)> = std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name() != ".git")
            .map(|e| (e.path().is_dir(), e.path()))
            .collect();
        found.extend(
            self.ui
                .changes
                .keys()
                .filter(|p| p.parent() == Some(folder) && !p.exists())
                .map(|p| (false, p.clone())),
        );
        found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        for (dir, path) in found {
            let ignored =
                ignored || repo.is_some_and(|r| r.is_path_ignored(&path).unwrap_or(false));
            let Ok(relative) = path.strip_prefix(&self.ui.root).map(PathBuf::from) else {
                continue;
            };
            let open = dir && self.ui.expanded.contains(&relative);
            rows.push(Row {
                depth,
                path: relative,
                dir,
                open,
                ignored,
            });
            if open {
                self.read_folder(&path, depth + 1, ignored, repo, rows);
            }
        }
    }

    pub(super) fn switch_profile(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.config.switch(name);
        for ((_, slot), picker) in SLOTS.iter().zip(self.ui.pickers.clone()) {
            let value = *slot(&mut self.config.theme.colors);
            picker.update(cx, |p, cx| p.set_value(value, window, cx));
        }
        for (name, picker) in self.ui.code_pickers.clone() {
            let value = self
                .config
                .syntax
                .get(name)
                .and_then(|v| color(v))
                .unwrap_or(if name == "gutter" {
                    self.config.theme.colors.background
                } else {
                    self.config.theme.colors.foreground
                });
            picker.update(cx, |p, cx| p.set_value(value, window, cx));
        }
        self.apply_theme(cx);
        self.autosave(cx);
    }

    pub(super) fn pop_out(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(document) = self.documents.iter().nth(index) else {
            return;
        };
        let Some(path) = document
            .path
            .clone()
            .filter(|p| document.saved && p.is_file())
        else {
            self.ui.notice = "Save the file before moving it to a new window".into();
            return cx.notify();
        };
        self.close_document(index, cx);
        // Opened after this update finishes, because a new window draws at once.
        cx.defer(move |cx| {
            let options = WindowOptions {
                titlebar: Some(TitleBar::title_bar_options()),
                window_decorations: Some(WindowDecorations::Client),
                ..Default::default()
            };
            let opened = cx.open_window(options, |window, cx| {
                let editor = cx.new(|cx| Editor::new(window, cx));
                editor.update(cx, |editor, cx| {
                    // Only the first window writes the config, so windows don't overwrite each other.
                    editor.ui.secondary = true;
                    editor.ui.hide_sidebar = true;
                    editor.start(window, cx);
                    editor.open_file(path, window, cx);
                });
                cx.new(|cx| gpui_component::Root::new(editor, window, cx))
            });
            opened.detach_and_log_err(cx);
        });
    }

    pub(super) fn title_bar(&self, cx: &mut Context<Self>) -> TitleBar {
        let button = |id: &'static str, label: &'static str| {
            self.row(id, label.into())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };
        let editor = cx.weak_entity();
        TitleBar::new()
            .on_close_window(move |_, window, cx| {
                if editor
                    .update(cx, |this, cx| this.may_close(cx))
                    .unwrap_or(true)
                {
                    window.remove_window();
                }
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .px(px(8.0))
                            .font_weight(FontWeight::BOLD)
                            .child("Fuculus"),
                    )
                    .child(
                        button("open-folder", "Open folder").on_click(
                            cx.listener(|this, _, window, cx| this.open_folder(window, cx)),
                        ),
                    )
                    .child(button("view-menu", "View ▾").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.ui.menu = !this.ui.menu;
                            cx.notify();
                        },
                    ))),
            )
    }

    pub(super) fn view_menu(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let colors = self.config.theme.colors;
        let items = [
            "Terminal",
            "Problems",
            "Explorer",
            "Toggle sidebar",
            "Move sidebar left/right",
            "Move panel bottom/right",
            "Move tab to new window",
            "Command palette",
        ];
        div()
            .id("menu")
            .occlude()
            .absolute()
            .top(px(34.0))
            .left(px(80.0))
            .w(px(230.0))
            .py(px(4.0))
            .bg(colors.background)
            .border_1()
            .border_color(colors.border)
            .rounded(px(6.0))
            .shadow_lg()
            .children(items.map(|item| {
                self.row(item, item.into())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.ui.menu = false;
                        match item {
                            "Terminal" => this.toggle_terminal(window, cx),
                            "Problems" => (this.ui.panel, this.ui.problems) = (true, true),
                            "Explorer" => {
                                (this.ui.view, this.ui.hide_sidebar) = (View::Files, false)
                            }
                            "Toggle sidebar" => this.ui.hide_sidebar = !this.ui.hide_sidebar,
                            "Move sidebar left/right" => {
                                this.config.sidebar_right = !this.config.sidebar_right
                            }
                            "Move panel bottom/right" => {
                                this.config.panel_right = !this.config.panel_right
                            }
                            "Move tab to new window" => {
                                if let Some(index) = this.active_document {
                                    this.pop_out(index, cx);
                                }
                            }
                            _ => {
                                this.quick_open(window, cx);
                                if let Some(input) = &this.ui.quick {
                                    input.update(cx, |i, cx| i.set_value(">", window, cx));
                                }
                            }
                        }
                        cx.notify();
                    }))
            }))
    }
}
