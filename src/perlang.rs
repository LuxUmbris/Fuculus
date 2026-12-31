//! Appearance per language: only what differs from the standard is stored.
use super::*;
use crate::config::Appearance;
use std::collections::BTreeMap;

fn differ(map: &mut BTreeMap<String, String>, key: &str, value: String, standard: Option<String>) {
    if standard.as_ref() == Some(&value) {
        map.remove(key);
    } else {
        map.insert(key.to_string(), value);
    }
}

impl Editor {
    pub(super) fn language(&self) -> &'static str {
        self.active_document().and_then(|d| d.path.as_deref()).map_or("text", crate::editor::language_of)
    }

    /// The standard look with the given language's differences on top.
    pub(super) fn look(&self, language: &str) -> Appearance {
        let own = self.config.languages.get(language).cloned().unwrap_or_default();
        let mut syntax = self.config.code_colors();
        syntax.extend(own.syntax);
        let c = &self.config.theme.colors;
        let mut colors: BTreeMap<String, String> = [("background", c.background), ("text", c.foreground), ("line", c.muted)]
            .into_iter().map(|(k, v)| (k.to_string(), hex(v))).collect();
        colors.extend(own.colors);
        Appearance { font_family: own.font_family.or(self.config.font_family.clone()), font_size: own.font_size.or(self.config.font_size), colors, syntax }
    }

    pub(super) fn follow_language(&mut self, cx: &mut Context<Self>) {
        let language = self.language();
        if self.ui.applied != language {
            self.apply_theme(cx);
        }
    }

    /// Stores a picked interface color for the chosen language. False if editing the standard.
    pub(super) fn own_color(&mut self, key: &str, value: Hsla) -> bool {
        let Some(language) = self.ui.scope.clone() else { return false };
        if !["background", "text", "line"].contains(&key) {
            self.ui.notice = "That color applies to all languages. Switch the scope to change it.".into();
            return true;
        }
        let standard = self.look("").colors.get(key).cloned();
        differ(&mut self.config.languages.entry(language).or_default().colors, key, hex(value), standard);
        true
    }

    pub(super) fn own_syntax(&mut self, key: &str, value: Hsla) -> bool {
        let Some(language) = self.ui.scope.clone() else { return false };
        let standard = self.config.code_colors().get(key).cloned();
        differ(&mut self.config.languages.entry(language).or_default().syntax, key, hex(value), standard);
        true
    }

    pub(super) fn own_font(&mut self, text: &str, is_font: bool) -> bool {
        let Some(language) = self.ui.scope.clone() else { return false };
        let standard = (self.config.font_family.clone(), self.config.font_size.unwrap_or(14.0));
        let own = self.config.languages.entry(language).or_default();
        if is_font {
            own.font_family = Some(text.to_string()).filter(|t| !t.is_empty() && Some(t) != standard.0.as_ref());
        } else if let Some(size) = text.parse::<f32>().ok().filter(|n| (8.0..=40.0).contains(n)) {
            own.font_size = Some(size).filter(|s| *s != standard.1);
        }
        true
    }

    /// Shows the values of the chosen scope in the pickers and font fields.
    pub(super) fn refresh_pickers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let look = self.look(self.ui.scope.as_deref().unwrap_or(""));
        for (((_, slot), picker), key) in SLOTS.iter().zip(self.ui.pickers.clone()).zip(["background", "text", "accent", "primary", "border", "line"]) {
            let value = look.colors.get(key).and_then(|v| color(v)).unwrap_or(*slot(&mut self.config.theme.colors));
            picker.update(cx, |p, cx| p.set_value(value, window, cx));
        }
        for (name, picker) in self.ui.code_pickers.clone() {
            let fallback = if name == "gutter" { "background" } else { "text" };
            if let Some(value) = look.syntax.get(name).or(look.colors.get(fallback)).and_then(|v| color(v)) {
                picker.update(cx, |p, cx| p.set_value(value, window, cx));
            }
        }
        if let Some(input) = &self.ui.font {
            input.update(cx, |i, cx| i.set_value(look.font_family.clone().unwrap_or_default(), window, cx));
        }
        if let Some(input) = &self.ui.size {
            input.update(cx, |i, cx| i.set_value(look.font_size.unwrap_or(14.0).to_string(), window, cx));
        }
    }

    pub(super) fn scope_rows(&self, panel: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        let shown = self.ui.scope.clone().unwrap_or_else(|| "all languages".into());
        panel
            .child(self.row("scope", format!("Editing: {shown}  ⇄")).on_click(cx.listener(|this, _, window, cx| {
                let language = this.language();
                this.ui.scope = match this.ui.scope {
                    None if language != "text" => Some(language.to_string()),
                    None => {
                        this.ui.notice = "Open a file to edit its language's appearance".into();
                        None
                    }
                    Some(_) => None,
                };
                this.refresh_pickers(window, cx);
                cx.notify();
            })))
            .when_some(self.ui.scope.clone(), |panel, language| {
                panel.child(self.row("scope-reset", format!("Reset {language} to standard")).on_click(cx.listener(move |this, _, window, cx| {
                    this.config.languages.remove(&language);
                    this.refresh_pickers(window, cx);
                    this.apply_theme(cx);
                    this.autosave(cx);
                })))
            })
    }
}
