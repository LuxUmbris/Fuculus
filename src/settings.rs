//! The settings panel, extra commands and small conveniences.
use super::*;

type Flag = fn(&mut Config) -> &mut bool;

/// One list drives both the panel and the command palette.
const TOGGLES: [(&str, &str, Flag); 11] = [
    ("EDITOR", "Line numbers", |c| &mut c.line_numbers),
    ("EDITOR", "Minimap", |c| &mut c.minimap),
    ("EDITOR", "Word wrap", |c| &mut c.word_wrap),
    ("EDITOR", "Indent guides", |c| &mut c.indent_guides),
    ("EDITOR", "Code folding", |c| &mut c.folding),
    ("EDITOR", "Show whitespace", |c| &mut c.show_whitespace),
    ("SAVING", "Auto save", |c| &mut c.auto_save),
    ("SAVING", "Format on save", |c| &mut c.format_on_save),
    ("SAVING", "Trim trailing spaces", |c| &mut c.trim_whitespace),
    ("SAVING", "End file with a newline", |c| &mut c.final_newline),
    ("LANGUAGE", "Hover popup with definition button", |c| &mut c.hover_button),
];

const EXTRA: [&str; 12] = [
    "Preferences: Settings", "File: Save all", "File: Reopen closed tab",
    "File: Close other tabs", "File: Close saved tabs", "File: Copy path", "File: Copy relative path",
    "File: Reveal in file manager", "Go: Next problem", "Go: Next tab", "Go: Previous tab", "Go: Go to line",
];

impl Editor {
    pub(super) fn extra_commands(&self) -> Vec<String> {
        EXTRA.iter().map(|c| c.to_string())
            .chain(TOGGLES.iter().map(|t| format!("Toggle: {}", t.1)))
            .chain(self.config.recent.iter().map(|p| format!("Open recent: {p}")))
            .collect()
    }

    /// Returns false for commands handled elsewhere.
    pub(super) fn extra_command(&mut self, command: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(label) = command.strip_prefix("Toggle: ") {
            if let Some((_, _, flag)) = TOGGLES.iter().find(|t| t.1 == label) {
                self.flip(*flag, window, cx);
                return true;
            }
        }
        if let Some(path) = command.strip_prefix("Open recent: ") {
            self.set_folder(PathBuf::from(path), window, cx);
            return true;
        }
        if let Some(line) = command.strip_prefix("Go to line ").and_then(|n| n.parse::<u32>().ok()) {
            self.go_to_line(line.saturating_sub(1), window, cx);
            return true;
        }
        let path = self.active_document().and_then(|d| d.path.clone());
        match command {
            "Preferences: Settings" => (self.ui.view, self.ui.hide_sidebar) = (View::Settings, false),
            "File: Save all" => {
                let unsaved: Vec<PathBuf> = self.documents.iter().filter(|d| !d.saved).filter_map(|d| d.path.clone()).collect();
                for path in unsaved {
                    self.write_document(path, cx);
                }
            }
            "File: Reopen closed tab" => {
                if let Some(path) = self.ui.closed.pop() {
                    self.open_file(path, window, cx);
                }
            }
            // Unsaved tabs are always kept.
            "File: Close other tabs" | "File: Close saved tabs" => {
                let keep = (command == "File: Close other tabs").then_some(self.active_document).flatten();
                let closing: Vec<usize> = self.documents.iter().enumerate().filter(|(i, d)| d.saved && Some(*i) != keep).map(|(i, _)| i).collect();
                for index in closing.into_iter().rev() {
                    self.close_tab(index, cx);
                }
            }
            "File: Copy path" | "File: Copy relative path" => {
                if let Some(path) = path {
                    let shown = if command.ends_with("relative path") { path.strip_prefix(&self.ui.root).unwrap_or(&path) } else { &path };
                    cx.write_to_clipboard(ClipboardItem::new_string(shown.display().to_string()));
                    self.ui.notice = "Path copied".into();
                }
            }
            "File: Reveal in file manager" => {
                if let Some(path) = path {
                    cx.reveal_path(&path);
                }
            }
            "Go: Next problem" => self.next_problem(window, cx),
            "Go: Next tab" => self.step_tab(1, window, cx),
            "Go: Previous tab" => self.step_tab(-1, window, cx),
            "Go: Go to line" => self.palette(":", window, cx),
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(super) fn palette(&mut self, start: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.quick_open(window, cx);
        if let Some(input) = &self.ui.quick {
            input.update(cx, |i, cx| i.set_value(start, window, cx));
        }
    }

    pub(super) fn go_to_line(&mut self, line: u32, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(state) = self.active_document().map(|d| d.editor_state.clone()) {
            state.update(cx, |s, cx| {
                s.set_cursor_position(Position::new(line, 0), window, cx);
                s.focus(window, cx);
            });
        }
    }

    pub(super) fn next_problem(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.active_document().map(|d| d.editor_state.clone()) else { return };
        let current = state.read(cx).cursor_position().line as usize;
        let lines = || self.ui.shown.iter().map(|d| d.0);
        // The nearest one below, or back round to the first.
        match lines().filter(|l| *l > current).min().or_else(|| lines().min()) {
            Some(line) => self.go_to_line(line as u32, window, cx),
            None => self.ui.notice = "No problems in this file".into(),
        }
    }

    pub(super) fn step_tab(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.documents.len() as isize;
        let Some(active) = self.active_document else { return };
        self.ui.comparison = None;
        self.set_active_document((active as isize + step).rem_euclid(count) as usize, cx);
        if let Some(state) = self.active_document().map(|d| d.editor_state.clone()) {
            state.update(cx, |s, cx| s.focus(window, cx));
        }
    }

    pub(crate) fn apply_editor_settings(&self, state: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) {
        let c = &self.config;
        let (numbers, wrap, guides, folding, spaces) = (c.line_numbers, c.word_wrap, c.indent_guides, c.folding, c.show_whitespace);
        state.update(cx, |s, cx| {
            s.set_line_number(numbers, window, cx);
            s.set_soft_wrap(wrap, window, cx);
            s.set_indent_guides(guides, window, cx);
            s.set_folding(folding, window, cx);
            s.set_show_whitespaces(spaces, window, cx);
        });
    }

    fn flip(&mut self, flag: Flag, window: &mut Window, cx: &mut Context<Self>) {
        let value = flag(&mut self.config);
        *value = !*value;
        for state in self.documents.iter().map(|d| d.editor_state.clone()).collect::<Vec<_>>() {
            self.apply_editor_settings(&state, window, cx);
        }
        self.autosave(cx);
        cx.notify();
    }

    /// Tidies spaces and the final newline before a save, if asked to.
    pub(super) fn tidy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.active_document().map(|d| d.editor_state.clone()) else { return };
        let text = state.read(cx).value().to_string();
        let mut tidy = if self.config.trim_whitespace {
            text.split('\n').map(|l| l.trim_end_matches([' ', '\t'])).collect::<Vec<_>>().join("\n")
        } else {
            text.clone()
        };
        if self.config.final_newline && !tidy.is_empty() && !tidy.ends_with('\n') {
            tidy.push('\n');
        }
        if tidy != text {
            state.update(cx, |s, cx| {
                let at = s.cursor_position();
                s.set_value(tidy, window, cx);
                s.set_cursor_position(at, window, cx);
            });
            self.ui.edits += 1;
        }
    }

    /// Called five times a second: saves once typing has paused for a second.
    pub(super) fn auto_save(&mut self, cx: &mut Context<Self>) {
        if self.ui.auto_edits != self.ui.edits {
            (self.ui.auto_edits, self.ui.idle) = (self.ui.edits, 0);
            return;
        }
        self.ui.idle = self.ui.idle.saturating_add(1);
        if !self.config.auto_save || self.ui.idle != 5 || self.ui.saving > 0 {
            return;
        }
        let config = Config::path().ok();
        // A file that changed on disk waits for you to decide, and the config waits for Ctrl+S.
        let due: Vec<PathBuf> = self.documents.iter().filter(|d| !d.saved && d.path.as_ref().is_some_and(|p| p.is_file()))
            .filter_map(|d| d.path.clone())
            .filter(|p| Some(p) != config.as_ref() && !self.ui.conflicts.contains(p))
            .collect();
        for path in due {
            self.write_document(path, cx);
        }
    }

    pub(super) fn settings_panel(&mut self, panel: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        let muted = self.config.theme.colors.muted_foreground;
        let heading = |name: &'static str| div().px(px(10.0)).pt(px(12.0)).pb(px(4.0)).text_size(px(11.0)).text_color(muted).child(name);
        let mut panel = panel.child(self.row("to-config", "Edit config.toml →".into()).on_click(cx.listener(|this, _, window, cx| {
            this.choose(PathBuf::from(">Open config"), window, cx);
        })));
        let mut category = "";
        for (i, (group, label, flag)) in TOGGLES.into_iter().enumerate() {
            if group != category {
                category = group;
                panel = panel.child(heading(group));
            }
            let mark = if *flag(&mut self.config) { "☑" } else { "☐" };
            panel = panel.child(self.row(("toggle", i), format!("{mark}  {label}")).on_click(cx.listener(move |this, _, window, cx| this.flip(flag, window, cx))));
        }
        let size = self.config.tab_size;
        panel
            .child(heading("INDENTATION"))
            .child(self.row("tab-size", format!("Tab size: {size}")).on_click(cx.listener(move |this, _, _, cx| {
                this.set_tab_size(match size { 2 => 4, 4 => 8, _ => 2 }, cx);
                this.autosave(cx);
            })))
            .child(heading("APPEARANCE"))
            .map(|panel| self.scope_rows(panel, cx))
    }
}
