use super::*;

impl Editor {
    pub(super) fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        let unsaved = self
            .documents
            .iter()
            .filter(|d| !d.saved && d.path.is_some())
            .count();
        if unsaved == 0 || self.ui.close_warned == Some(self.ui.edits) {
            return true;
        }
        self.ui.close_warned = Some(self.ui.edits);
        self.ui.notice = format!("{unsaved} unsaved file(s). Close again to discard the changes.");
        cx.notify();
        false
    }

    pub(super) fn watch_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let Ok(paths) = this.update(cx, |this, _| {
                    this.documents
                        .iter()
                        .filter_map(|d| d.path.clone())
                        .collect::<Vec<_>>()
                }) else {
                    break;
                };
                let found = cx
                    .background_executor()
                    .spawn(async move {
                        paths
                            .into_iter()
                            .filter_map(|p| Some((std::fs::read_to_string(&p).ok()?, p)))
                            .collect::<Vec<_>>()
                    })
                    .await;
                let updated = this.update_in(cx, |this, window, cx| {
                    if this.ui.saving > 0 {
                        return;
                    }
                    for (text, path) in found {
                        let Some(document) = this
                            .documents
                            .iter_mut()
                            .find(|d| d.path.as_ref() == Some(&path))
                        else {
                            continue;
                        };
                        if document.disk == text {
                            continue;
                        }
                        if document.saved {
                            document.disk = text.clone();
                            document.editor_state.update(cx, |s, cx| {
                                let at = s.cursor_position();
                                s.set_value(text, window, cx);
                                s.set_cursor_position(at, window, cx);
                            });
                            this.ui.edits += 1;
                        } else {
                            this.ui.notice = format!(
                                "{} changed on disk while you were editing it",
                                path.display()
                            );
                        }
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
    }
}
