//! Side-by-side diff view, and sharing themes as files.
use super::*;
use crate::config::Profile;

impl Editor {
    pub(super) fn compare(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active_document().and_then(|d| d.path.clone()) else {
            return;
        };
        let root = self.ui.root.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let repo = git2::Repository::discover(&root).map_err(|e| e.to_string())?;
                    let full = std::path::absolute(&path).map_err(|e| e.to_string())?;
                    let name = repo
                        .workdir()
                        .and_then(|w| full.strip_prefix(w).ok())
                        .ok_or("The file is outside the repository")?
                        .display()
                        .to_string();
                    let rows = git::side_by_side(&root, &name).map_err(|e| e.to_string())?;
                    Ok::<_, String>((name, rows))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok((_, rows)) if rows.is_empty() => {
                        this.ui.notice = "No changes to compare".into()
                    }
                    Ok((name, rows)) => this.ui.comparison = Some((name, Arc::new(rows))),
                    Err(error) => this.ui.notice = format!("Could not compare: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn comparison_view(
        &self,
        name: &str,
        rows: Arc<Vec<git::Pair>>,
        cx: &mut Context<Self>,
    ) -> Div {
        let colors = self.config.theme.colors;
        let count = rows.len();
        let side = move |line: &Option<(u32, String)>, changed: bool, tint: u32| {
            let (number, text) = line
                .clone()
                .map_or((String::new(), String::new()), |(n, t)| (n.to_string(), t));
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .gap(px(8.0))
                .whitespace_nowrap()
                .when(changed, |d| d.bg(rgba(tint)))
                .child(
                    div()
                        .w(px(44.0))
                        .flex_shrink_0()
                        .text_color(colors.muted_foreground)
                        .child(number),
                )
                .child(text)
        };
        let list = uniform_list("comparison", count, move |range, _, _| {
            range
                .map(|i| {
                    let (old, new) = &rows[i];
                    let changed = old.as_ref().map(|l| &l.1) != new.as_ref().map(|l| &l.1);
                    div()
                        .flex()
                        .w_full()
                        .h(px(20.0))
                        .child(side(old, changed && old.is_some(), 0xe5646e33))
                        .child(div().w(px(1.0)).h_full().bg(colors.border))
                        .child(side(new, changed && new.is_some(), 0x7fbf7f33))
                })
                .collect::<Vec<_>>()
        });
        let font = self.config.font_family.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .text_size(px(self.config.font_size.unwrap_or(14.0)))
            .when_some(font, |d, f| d.font_family(SharedString::from(f)))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .px(px(10.0))
                    .child(format!("{name}:  last commit ↔ saved file"))
                    .child(
                        self.row("close-compare", "Close  Esc".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.ui.comparison = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(list.flex_1())
    }

    pub(super) fn export_theme(&mut self) {
        let profile = Profile {
            preset: self.config.preset,
            colors: self.config.colors.clone(),
            syntax: self.config.syntax.clone(),
        };
        let safe: String = self
            .config
            .profile
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { '-' })
            .collect();
        let path = self.ui.root.join(format!("{safe}.theme.toml"));
        let result = toml::to_string_pretty(&profile)
            .map_err(|e| e.to_string())
            .and_then(|text| {
                use std::io::Write;
                std::fs::File::create_new(&path)
                    .and_then(|mut f| f.write_all(text.as_bytes()))
                    .map_err(|e| e.to_string())
            });
        self.ui.notice = match result {
            Ok(()) => format!("Theme exported to {}", path.display()),
            Err(error) => format!("Could not export: {error}"),
        };
    }

    pub(super) fn import_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.active_document() else {
            return;
        };
        let stem = document.path.as_ref().and_then(|p| p.file_name()).map(|n| {
            n.to_string_lossy()
                .trim_end_matches(".toml")
                .trim_end_matches(".theme")
                .to_string()
        });
        let parsed = toml::from_str::<Profile>(&document.editor_state.read(cx).value());
        match (stem, parsed) {
            (Some(mut name), Ok(profile)) => {
                while PRESETS.iter().any(|p| p.0 == name)
                    || self.config.profiles.contains_key(&name)
                    || self.config.profile == name
                {
                    name.push_str(" (imported)");
                }
                self.config.profiles.insert(name.clone(), profile);
                self.switch_profile(&name, window, cx);
                self.ui.notice = format!("Imported theme “{name}”");
            }
            (_, Err(error)) => self.ui.notice = format!("Not a theme file: {}", error.message()),
            _ => {}
        }
    }
}
