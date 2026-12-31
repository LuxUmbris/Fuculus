use gpui::*;
use gpui_platform::*;

mod highlight;
mod languages;
mod minimap;
mod assist;
mod config;
mod document;
mod editor;
mod git;
mod lsp;
mod render;
mod run;
mod terminal;
mod theme;

fn main() {
    if let Some(folder) = std::env::args_os().nth(1) {
        if let Err(error) = std::env::set_current_dir(&folder) {
            eprintln!("Cannot open {}: {error}", folder.to_string_lossy());
        }
    }

    application().run(|cx: &mut App| {
        gpui_component::init(cx);
        highlight::install();
        languages::install();

        let bounds = Bounds::centered(None, size(px(1920.0), px(1080.0)), cx);

        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(520.0), px(320.0))),
                window_decorations: Some(WindowDecorations::Client),
                titlebar: Some(gpui_component::TitleBar::title_bar_options()),
                ..Default::default()
            },
            |window, cx| {
                cx.bind_keys([
                    KeyBinding::new("tab", terminal::SendTab, Some("Terminal")),
                    KeyBinding::new("shift-tab", terminal::SendBackTab, Some("Terminal")),
                ]);
                let editor = cx.new(|cx| editor::Editor::new(window, cx));

                editor.update(cx, |editor, cx| editor.start(window, cx));

                cx.new(|cx| gpui_component::Root::new(editor, window, cx))
            },
        )
        .detach_and_log_err(cx);
    });
}
