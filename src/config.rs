use crate::theme::{Theme, ThemePreset};
use directories::ProjectDirs;
use gpui::{Hsla, Rgba};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, error::Error, fs, io, path::PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub font_family: Option<String>,
    pub font_size: Option<f32>,
    pub tab_size: u8,
    pub format_on_save: bool,
    pub sidebar_width: f32,
    pub panel_height: f32,
    pub preset: ThemePreset,
    pub colors: BTreeMap<String, String>,
    pub syntax: BTreeMap<String, String>,
    pub formatters: BTreeMap<String, String>,
    pub sidebar_right: bool,
    pub hover_button: bool,
    pub line_numbers: bool,
    pub minimap: bool,
    pub word_wrap: bool,
    pub indent_guides: bool,
    pub folding: bool,
    pub show_whitespace: bool,
    pub auto_save: bool,
    pub trim_whitespace: bool,
    pub final_newline: bool,
    /// Folders opened lately, newest first.
    pub recent: Vec<String>,
    /// Per language, only what differs from the standard look.
    pub languages: BTreeMap<String, Appearance>,
    pub panel_right: bool,
    pub profile: String,
    pub profiles: BTreeMap<String, Profile>,
    #[serde(skip)]
    pub theme: Theme,
}

impl Default for Config {
    fn default() -> Self {
        let pairs = |list: &[(&str, &str)]| {
            list.iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        let preset = ThemePreset::default();
        Self {
            font_family: None,
            font_size: Some(14.0),
            tab_size: 4,
            line_numbers: true,
            minimap: false,
            word_wrap: true,
            indent_guides: true,
            folding: true,
            show_whitespace: false,
            auto_save: false,
            trim_whitespace: false,
            final_newline: false,
            recent: Vec::new(),
            languages: BTreeMap::new(),
            format_on_save: false,
            sidebar_width: 260.0,
            panel_height: 200.0,
            preset,
            colors: BTreeMap::new(),
            syntax: pairs(&[
                ("keyword", "#c792ea"),
                ("type", "#ffcb6b"),
                ("function", "#82aaff"),
                ("variable", "#d6deeb"),
                ("string", "#c3e88d"),
                ("comment", "#7a8699"),
                ("number", "#f78c6c"),
                ("boolean", "#1020da"),
                ("enum", "#7fdbca"),
                ("constructor", "#ff9cac"),
                ("preproc", "#e5a0ff"),
            ]),
            formatters: pairs(&[
                ("rust", "rustfmt --edition 2024 --emit stdout"),
                ("python", "ruff format -"),
                ("c", "clang-format --assume-filename={file}"),
                ("cpp", "clang-format --assume-filename={file}"),
                ("toml", "taplo format -"),
                ("json", "jq ."),
                ("bash", "shfmt"),
            ]),
            theme: Theme::from(preset),
            sidebar_right: false,
            hover_button: true,
            panel_right: false,
            profile: "Soft dark".into(),
            profiles: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub preset: ThemePreset,
    #[serde(default)]
    pub colors: BTreeMap<String, String>,
    #[serde(default)]
    pub syntax: BTreeMap<String, String>,
}

pub const PRESETS: [(&str, ThemePreset); 5] = [
    ("Dark", ThemePreset::Dark),
    ("Soft dark", ThemePreset::SoftDark),
    ("Light", ThemePreset::Light),
    ("Medium", ThemePreset::Medium),
    ("Deep blue", ThemePreset::DeepBlue),
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f32>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub colors: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub syntax: BTreeMap<String, String>,
}

pub fn hex(color: Hsla) -> String {
    let c = Rgba::from(color);
    let byte = |v: f32| (v * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(c.r), byte(c.g), byte(c.b))
}

pub fn color(text: &str) -> Option<Hsla> {
    let digits = text.strip_prefix('#').filter(|d| d.len() == 6)?;
    u32::from_str_radix(digits, 16)
        .ok()
        .map(|v| gpui::rgb(v).into())
}

impl Config {
    pub fn path() -> io::Result<PathBuf> {
        let dirs = ProjectDirs::from("", "", "Fuculus")
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "No config directory"))?;
        Ok(dirs.config_dir().join("config.toml"))
    }

    pub fn load() -> Result<Self, Box<dyn Error + Send + Sync>> {
        let mut config: Self = match fs::read_to_string(Self::path()?) {
            Ok(contents) => toml::from_str(&contents)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::default(),
            Err(error) => return Err(error.into()),
        };
        config.rebuild_theme();
        Ok(config)
    }

    fn rebuild_theme(&mut self) {
        self.theme = Theme::from(self.preset);
        for (name, value) in &self.colors {
            let Some(value) = color(value) else { continue };
            let colors = &mut self.theme.colors;
            match name.as_str() {
                "background" => colors.background = value,
                "text" => colors.foreground = value,
                "accent" => colors.accent = value,
                "primary" => colors.primary = value,
                "border" => colors.border = value,
                "line" => colors.muted = value,
                _ => {}
            }
        }
    }

    /// Code colours, with defaults for any the saved theme predates.
    pub fn code_colors(&self) -> BTreeMap<String, String> {
        let mut colors = Self::default().syntax;
        colors.extend(self.syntax.clone());
        colors
    }

    pub fn stash(&mut self) {
        let current = Profile {
            preset: self.preset,
            colors: self.colors.clone(),
            syntax: self.syntax.clone(),
        };
        self.profiles.insert(self.profile.clone(), current);
    }

    pub fn switch(&mut self, name: &str) {
        self.stash();
        let preset = PRESETS
            .iter()
            .find(|p| p.0 == name)
            .map_or(self.preset, |p| p.1);
        let next = self.profiles.get(name).cloned().unwrap_or_else(|| Profile {
            preset,
            colors: BTreeMap::new(),
            syntax: Self::default().syntax,
        });
        (self.preset, self.colors, self.syntax) = (next.preset, next.colors, next.syntax);
        self.profile = name.to_string();
        self.rebuild_theme();
    }

    pub fn save(&self) -> Result<(), Box<dyn Error + Send + Sync>> {
        let path = Self::path()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        if let Ok(old) = fs::read_to_string(&path) {
            if toml::from_str::<Self>(&old).is_err() {
                fs::write(path.with_extension("toml.bak"), old)?;
            }
        }
        fs::write(path, toml::to_string_pretty(self)?)?;
        Ok(())
    }
}
