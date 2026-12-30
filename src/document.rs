use gpui::Entity;
use gpui_component::input::EditorState;

use std::path::PathBuf;

pub struct Document {
    pub editor_state: Entity<EditorState>,
    pub path: Option<PathBuf>,
    pub saved: bool,
    pub disk: String,
}

impl Document {
    pub fn new(editor_state: Entity<EditorState>, path: PathBuf) -> Self {
        Self {
            editor_state,
            path: Some(path),
            saved: true,
            disk: String::new(),
        }
    }

    pub fn unnamed(editor_state: Entity<EditorState>) -> Self {
        Self {
            editor_state,
            path: None,
            saved: false,
            disk: String::new(),
        }
    }
}
