use gpui::rgb;
use gpui_component::{highlighter::HighlightThemeStyle, theme::ThemeColor};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(default)]
pub struct Theme {
    pub colors: ThemeColor,
    pub style: HighlightThemeStyle,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreset {
    Dark,
    #[default]
    SoftDark,
    Light,
    Medium,
    DeepBlue,
}

impl Default for Theme {
    fn default() -> Self {
        Self::from(ThemePreset::SoftDark)
    }
}

fn editor_style(colors: &ThemeColor) -> HighlightThemeStyle {
    let mut style = HighlightThemeStyle::default();

    style.editor_background = Some(colors.background);
    style.editor_foreground = Some(colors.foreground);

    style.editor_active_line = Some(colors.muted);
    style.editor_line_number = Some(colors.muted_foreground);
    style.editor_active_line_number = Some(colors.foreground);
    style.editor_gutter_background = Some(colors.background);

    style.editor_invisible = Some(colors.border);

    style
}

impl From<ThemePreset> for Theme {
    fn from(preset: ThemePreset) -> Self {
        let colors = match preset {
            ThemePreset::Dark => *ThemeColor::dark(),

            ThemePreset::Light => *ThemeColor::light(),

            ThemePreset::SoftDark => {
                let mut colors = *ThemeColor::dark();

                colors.background = rgb(0x252A32).into();
                colors.foreground = rgb(0xC7D0DC).into();

                colors.accent = rgb(0x333B47).into();
                colors.accent_foreground = rgb(0xC7D0DC).into();

                colors.primary = rgb(0x91A9C4).into();
                colors.primary_foreground = rgb(0x171C23).into();

                colors.border = rgb(0x363E4A).into();
                colors.input = rgb(0x363E4A).into();
                colors.muted = rgb(0x2C323C).into();
                colors.muted_foreground = rgb(0x9AA8B8).into();

                colors.tab_bar = rgb(0x1F232A).into();
                colors.tab = rgb(0x252A32).into();
                colors.tab_active = rgb(0x333B47).into();
                colors.tab_active_foreground = rgb(0xC7D0DC).into();

                colors.caret = rgb(0x91A9C4).into();
                colors.ring = rgb(0x91A9C4).into();
                colors.selection = rgb(0x333B47).into();

                colors
            }

            ThemePreset::Medium => {
                let mut colors = *ThemeColor::dark();

                colors.background = rgb(0x454D59).into();
                colors.foreground = rgb(0xD5DCE5).into();

                colors.accent = rgb(0x596575).into();
                colors.primary = rgb(0xA0B4CC).into();

                colors.border = rgb(0x606B7A).into();
                colors.muted = rgb(0x515B68).into();
                colors.muted_foreground = rgb(0xABB6C5).into();

                colors
            }

            ThemePreset::DeepBlue => {
                let mut colors = *ThemeColor::dark();

                colors.background = rgb(0x202B3A).into();
                colors.foreground = rgb(0xC7D5E5).into();

                colors.accent = rgb(0x344B66).into();
                colors.accent_foreground = rgb(0xC7D5E5).into();

                colors.primary = rgb(0x79A6D2).into();
                colors.primary_foreground = rgb(0x202B3A).into();

                colors.border = rgb(0x3C5068).into();
                colors.input = rgb(0x3C5068).into();
                colors.muted = rgb(0x2B3B50).into();
                colors.muted_foreground = rgb(0x91A8C2).into();

                colors.tab_bar = rgb(0x192534).into();
                colors.tab = rgb(0x202B3A).into();
                colors.tab_active = rgb(0x344B66).into();
                colors.tab_active_foreground = rgb(0xC7D5E5).into();

                colors.caret = rgb(0x79A6D2).into();
                colors.ring = rgb(0x79A6D2).into();
                colors.selection = rgb(0x344B66).into();

                colors
            }
        };

        let style = editor_style(&colors);

        Self { colors, style }
    }
}
