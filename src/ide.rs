//! Toolbar, go to definition, file operations and async formatting
use super::*;
use gpui_component::input::ToggleCodeActions;
use gpui_component::text::TextView;

#[derive(Clone, Copy, PartialEq)]
pub enum FileOp {
    NewFile,
    NewFolder,
    Rename,
    Delete,
}
const OPS: [(&str, FileOp); 4] = [
    ("New file", FileOp::NewFile),
    ("New folder", FileOp::NewFolder),
    ("Rename", FileOp::Rename),
    ("Delete (to trash)", FileOp::Delete),
];

impl Editor {
    pub(super) fn toolbar(&self, cx: &mut Context<Self>) -> Div {
        let markdown = self
            .active_document()
            .and_then(|d| d.path.as_ref())
            .is_some_and(|p| p.extension().is_some_and(|e| e == "md"));
        div()
            .flex()
            .flex_shrink_0()
            .gap(px(4.0))
            .px(px(6.0))
            .child(
                self.row("go-definition", "Go to definition  F12".into())
                    .on_click(cx.listener(|this, _, window, cx| this.go_to_definition(window, cx))),
            )
            .child(
                self.row("quick-fix", "Quick fix  Ctrl+.".into())
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Some(state) = this.active_document().map(|d| d.editor_state.clone())
                        {
                            state.update(cx, |s, cx| s.focus(window, cx));
                            window.defer(cx, |window, cx| {
                                window.dispatch_action(Box::new(ToggleCodeActions), cx)
                            });
                        }
                    })),
            )
            .when(markdown, |d| {
                d.child(
                    self.row(
                        "preview",
                        if self.ui.preview {
                            "Show code"
                        } else {
                            "Show preview"
                        }
                        .into(),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.ui.preview = !this.ui.preview;
                        cx.notify();
                    })),
                )
            })
    }

    pub(crate) fn show_hover(
        &mut self,
        hover: Option<(String, lsp_types::Position, Point<Pixels>)>,
        cx: &mut Context<Self>,
    ) {
        if self.ui.hover != hover {
            self.ui.hover = hover;
            cx.notify();
        }
    }

    pub(super) fn hover_card(
        &self,
        (body, at, anchor): (String, lsp_types::Position, Point<Pixels>),
        cx: &mut Context<Self>,
    ) -> Div {
        let colors = self.config.theme.colors;
        div()
            .absolute()
            .left(anchor.x)
            .top(anchor.y + px(14.0))
            .occlude()
            .w(px(480.0))
            .flex()
            .flex_col()
            .bg(colors.background)
            .border_1()
            .border_color(colors.border)
            .rounded(px(6.0))
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.show_hover(None, cx)))
            .child(
                div()
                    .id("hover-text")
                    .max_h(px(240.0))
                    .overflow_y_scroll()
                    .p(px(8.0))
                    .text_size(px(12.0))
                    .child(TextView::markdown("hover-markdown", body)),
            )
            .child(
                self.row("hover-definition", "Go to definition  F12".into())
                    .border_t_1()
                    .border_color(colors.border)
                    .text_color(colors.primary)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_hover(None, cx);
                        if let Some(state) = this.active_document().map(|d| d.editor_state.clone())
                        {
                            state.update(cx, |s, cx| s.set_cursor_position(at, window, cx));
                            this.go_to_definition(window, cx);
                        }
                    })),
            )
    }

    pub(super) fn editor_body(&self, document: &crate::document::Document, cx: &App) -> AnyElement {
        let markdown = document
            .path
            .as_ref()
            .is_some_and(|p| p.extension().is_some_and(|e| e == "md"));
        if self.ui.preview && markdown {
            let text = document.editor_state.read(cx).value();
            return div()
                .id("preview")
                .size_full()
                .overflow_y_scroll()
                .p(px(20.0))
                .child(TextView::markdown("markdown", text))
                .into_any_element();
        }
        let editor = CodeEditor::new(&document.editor_state).size_full();
        if !self.config.minimap {
            return editor.into_any_element();
        }
        let colors = self.config.theme.colors;
        let overview = crate::minimap::minimap(
            document.editor_state.clone(),
            self.ui.marks.clone(),
            colors.foreground,
            colors.border,
            self.ui.minimap_drag.clone(),
        );
        div()
            .size_full()
            .flex()
            .child(div().flex_1().min_w_0().h_full().child(editor))
            .child(overview)
            .into_any_element()
    }

    pub(super) fn go_to_definition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.active_document() else {
            return;
        };
        let Some(path) = document
            .path
            .as_ref()
            .and_then(|p| std::path::absolute(p).ok())
        else {
            return;
        };
        let at = document.editor_state.read(cx).cursor_position();
        let Some(answer) = self.lsp.request(
            &self.ui.root,
            &path,
            "textDocument/definition",
            at.line,
            at.character,
        ) else {
            self.ui.notice = "No language server for this file".into();
            return cx.notify();
        };
        cx.spawn_in(window, async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move {
                    answer
                        .recv_timeout(Duration::from_secs(5))
                        .unwrap_or_default()
                })
                .await;
            let first = if reply.is_array() {
                reply[0].clone()
            } else {
                reply
            };
            let uri = first["uri"]
                .as_str()
                .or(first["targetUri"].as_str())
                .map(str::to_string);
            let range = if first["range"].is_null() {
                &first["targetSelectionRange"]
            } else {
                &first["range"]
            };
            let line = range["start"]["line"].as_u64().unwrap_or(0) as u32;
            let column = range["start"]["character"].as_u64().unwrap_or(0) as u32;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(target) = uri.as_deref().and_then(crate::lsp::path_of) else {
                    this.ui.notice = "No definition found".into();
                    return cx.notify();
                };
                this.open_then(target, window, cx, move |state, window, cx| {
                    state.update(cx, |s, cx| {
                        s.set_cursor_position(Position::new(line, column), window, cx)
                    });
                });
            });
        })
        .detach();
    }

    /// typing has higher priority than the formatter
    pub(super) fn format_then(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.active_document() else {
            return;
        };
        let Some(path) = document.path.clone() else {
            return;
        };
        let language = crate::editor::language_of(&path);
        let Some(command) = self.config.formatters.get(language).cloned().or_else(|| crate::languages::formatter(language)) else {
            if save {
                self.write_document(path, cx)
            }
            return;
        };
        let state = document.editor_state.clone();
        let text = state.read(cx).value().to_string();
        let command = command.replace("{file}", &format!("\"{}\"", path.display()));
        let (root, input) = (self.ui.root.clone(), text.clone());
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::run::format(&command, &root, &input) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(new) if new != text && state.read(cx).value() == text.as_str() => state
                        .update(cx, |s, cx| {
                            let at = s.cursor_position();
                            s.set_value(new, window, cx);
                            s.set_cursor_position(at, window, cx);
                            this.ui.edits += 1;
                        }),
                    Ok(_) => {}
                    Err(error) => this.ui.notice = format!("Formatter: {error}"),
                }
                if save {
                    this.write_document(path, cx)
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn file_menu(&self, at: Point<Pixels>, cx: &mut Context<Self>) -> Stateful<Div> {
        let colors = self.config.theme.colors;
        div()
            .id("file-menu")
            .occlude()
            .absolute()
            .left(at.x)
            .top(at.y)
            .w(px(180.0))
            .py(px(4.0))
            .bg(colors.background)
            .border_1()
            .border_color(colors.border)
            .rounded(px(6.0))
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.ui.file_menu = None;
                cx.notify();
            }))
            .children(OPS.map(|(label, op)| {
                self.row(label, label.into())
                    .on_click(cx.listener(move |this, _, window, cx| this.begin(op, window, cx)))
            }))
    }

    pub(super) fn file_buttons(&self, cx: &mut Context<Self>) -> Div {
        div().flex().children(
            [
                ("＋File", FileOp::NewFile),
                ("＋Folder", FileOp::NewFolder),
                ("Rename", FileOp::Rename),
                ("Delete", FileOp::Delete),
            ]
            .map(|(label, op)| {
                self.row(label, label.into())
                    .text_size(px(11.0))
                    .on_click(cx.listener(move |this, _, window, cx| this.begin(op, window, cx)))
            }),
        )
    }

    pub(super) fn begin(&mut self, op: FileOp, window: &mut Window, cx: &mut Context<Self>) {
        self.ui.file_menu = None;
        if matches!(op, FileOp::Rename | FileOp::Delete) && self.ui.selected.is_empty() {
            self.ui.notice = "Select a file first (Ctrl/Cmd+click selects several)".into();
            return cx.notify();
        }
        let current = match op {
            FileOp::Rename => self
                .ui
                .selected
                .iter()
                .next()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            FileOp::Delete => format!("delete {} item(s)? Press Enter", self.ui.selected.len()),
            _ => String::new(),
        };
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Name…")
                .default_value(current)
        });
        cx.subscribe_in(
            &input,
            window,
            move |this, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let name = input.read(cx).value().trim().to_string();
                    this.ui.prompt = None;
                    this.apply(op, name, cx);
                }
            },
        )
        .detach();
        input.update(cx, |i, cx| i.focus(window, cx));
        self.ui.prompt = Some(input);
        cx.notify();
    }

    fn apply(&mut self, op: FileOp, name: String, cx: &mut Context<Self>) {
        let selected: Vec<PathBuf> = self
            .ui
            .selected
            .iter()
            .map(|p| self.ui.root.join(p))
            .collect();
        let folder = selected
            .first()
            .map(|p| {
                if p.is_dir() {
                    p.clone()
                } else {
                    p.parent().unwrap_or(p).to_path_buf()
                }
            })
            .unwrap_or_else(|| self.ui.root.clone());
        if op != FileOp::Delete && (name.is_empty() || name.contains(['/', '\\']) || name == "..") {
            self.ui.notice = "That is not a valid file name".into();
            return cx.notify();
        }
        let open: Vec<PathBuf> = self
            .documents
            .iter()
            .filter(|d| !d.saved)
            .filter_map(|d| d.path.as_ref().and_then(|p| std::path::absolute(p).ok()))
            .collect();
        if matches!(op, FileOp::Rename | FileOp::Delete)
            && open
                .iter()
                .any(|p| selected.iter().any(|s| p.starts_with(s)))
        {
            self.ui.notice = "Save or close the unsaved tabs for these files first".into();
            return cx.notify();
        }
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    use std::fs;
                    match op {
                        FileOp::NewFile => fs::File::create_new(folder.join(&name))
                            .map(drop)
                            .map_err(|e| e.to_string()),
                        FileOp::NewFolder => {
                            fs::create_dir(folder.join(&name)).map_err(|e| e.to_string())
                        }
                        FileOp::Rename => {
                            let Some(old) = selected.first() else {
                                return Ok(());
                            };
                            let new = old.with_file_name(&name);
                            if new.exists() {
                                return Err("A file with that name exists".to_string());
                            }
                            fs::rename(old, new).map_err(|e| e.to_string())
                        }
                        FileOp::Delete => trash::delete_all(&selected).map_err(|e| e.to_string()),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        let gone: Vec<usize> = this
                            .documents
                            .iter()
                            .enumerate()
                            .filter(|(_, d)| {
                                d.saved
                                    && d.path.as_ref().is_some_and(|p| {
                                        !p.exists() && p.extension().is_none_or(|e| e != "diff")
                                    })
                            })
                            .map(|(i, _)| i)
                            .collect();
                        for index in gone.into_iter().rev() {
                            this.close_document(index, cx);
                        }
                        this.ui.selected.clear();
                    }
                    Err(error) => this.ui.notice = error,
                }
                this.rebuild_tree();
                cx.notify();
            });
        })
        .detach();
    }
}
