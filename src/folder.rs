//! Switching the project folder.
use super::*;

impl Editor {
    pub(super) fn open_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let reply = answer.await;
            let _ = this.update_in(cx, |this, window, cx| match reply {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        this.set_folder(path, window, cx);
                    }
                }
                Ok(Ok(None)) => {}
                _ => this.ask_folder(window, cx),
            });
        })
        .detach();
    }

    fn ask_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.ui.root.display().to_string();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Folder path…")
                .default_value(current)
        });
        cx.subscribe_in(
            &input,
            window,
            |this, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let path = PathBuf::from(input.read(cx).value().trim().to_string());
                    this.ui.prompt = None;
                    this.set_folder(path, window, cx);
                }
            },
        )
        .detach();
        input.update(cx, |i, cx| i.focus(window, cx));
        self.ui.prompt = Some(input);
        cx.notify();
    }

    pub(super) fn set_folder(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if self.documents.iter().any(|d| !d.saved && d.path.is_some()) || self.ui.saving > 0 {
            self.ui.notice = "Save or close your unsaved tabs before opening another folder".into();
            return;
        }
        let Ok(path) = std::fs::canonicalize(&path).and_then(|p| {
            if p.is_dir() {
                std::env::set_current_dir(&p).map(|_| p)
            } else {
                Err(std::io::ErrorKind::NotADirectory.into())
            }
        }) else {
            self.ui.notice = format!("Cannot open folder: {}", path.display());
            return;
        };
        while !self.documents.is_empty() {
            self.close_document(0, cx);
        }
        self.lsp = Default::default();
        self.ui.terminal = None;
        self.ui.panel = false;
        self.ui.files.clear();
        self.ui.changes.clear();
        self.ui.branch.clear();
        self.ui.expanded.clear();
        self.ui.selected.clear();
        self.ui.problem_files.clear();
        self.ui.shown.clear();
        self.ui.server.clear();
        self.ui.comparison = None;
        self.ui.quick = None;
        self.ui.hover = None;
        self.ui.notice = format!("Opened {}", path.display());
        let shown = path.display().to_string();
        self.config.recent.retain(|p| p != &shown);
        self.config.recent.insert(0, shown);
        self.config.recent.truncate(8);
        self.ui.closed.clear();
        self.ui.conflicts.clear();
        self.ui.root = path;
        self.ui.view = View::Files;
        self.ui.hide_sidebar = false;
        self.rebuild_tree();
        if let Some(focus) = &self.ui.focus {
            focus.focus(window, cx);
        }
    }
}
