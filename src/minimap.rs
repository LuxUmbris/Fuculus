//! A small overview of the whole file beside the editor, drawn as tiny bars.
use gpui::prelude::*;
use gpui::*;
use gpui_component::input::{EditorState, RopeExt};
use std::{cell::Cell, rc::Rc};

const WIDTH: f32 = 90.0;
/// Height of one line in the overview.
const ROW: f32 = 3.0;

/// First line, last line and severity (1 is an error, 2 a warning).
pub type Mark = (usize, usize, u64);

/// Scrolls the editor so that `line` is in the middle.
fn show_line(state: &Entity<EditorState>, line: usize, cx: &mut App) {
    state.update(cx, |s, cx| {
        let (Some(visible), Some(height)) = (s.visible_row_range(), s.line_height()) else { return };
        // Moving relative to what is on screen stays close even with wrapped lines.
        let rows = line as f32 - (visible.start + visible.end) as f32 / 2.0;
        let at = s.scroll_offset();
        s.set_scroll_offset(point(at.x, (at.y - height * rows).min(px(0.0))), cx);
    });
}

pub fn minimap(state: Entity<EditorState>, marks: Vec<Mark>, text_color: Hsla, border: Hsla, dragging: Rc<Cell<bool>>) -> impl IntoElement {
    let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, cx: &mut App| {
        let editor = state.read(cx);
        let text = editor.text().clone();
        let total = text.lines_len();
        let visible = editor.visible_row_range().unwrap_or(0..1);
        // A long file moves the overview along with the editor.
        let height = f32::from(bounds.size.height);
        let hidden = (total as f32 * ROW - height).max(0.0);
        let progress = visible.start as f32 / total.saturating_sub(visible.len()).max(1) as f32;
        let shift = hidden * progress.min(1.0);
        let top = |line: usize| bounds.origin.y + px(line as f32 * ROW - shift);
        let strip = |y: Pixels, x: f32, width: f32, height: f32| Bounds::new(point(bounds.origin.x + px(x), y), size(px(width), px(height)));

        window.paint_quad(fill(strip(bounds.origin.y, 0.0, 1.0, height), border));
        let first = (shift / ROW) as usize;
        let last = (first + (height / ROW) as usize + 1).min(total);
        for line in first..last {
            let severity = marks.iter().filter(|m| (m.0..=m.1).contains(&line)).map(|m| m.2).min();
            if let Some(level @ (1 | 2)) = severity {
                let tint = if level == 1 { rgb(0xf14c4c) } else { rgb(0xe2a03f) };
                window.paint_quad(fill(strip(top(line), 1.0, WIDTH - 1.0, ROW), tint));
                continue;
            }
            // One bar per word, a pixel for each character.
            let mut start = None;
            let slice = text.slice_line(line).to_string();
            for (column, c) in slice.chars().chain([' ']).take(WIDTH as usize).enumerate() {
                match (c.is_whitespace(), start) {
                    (false, None) => start = Some(column),
                    (true, Some(from)) => {
                        window.paint_quad(fill(strip(top(line), 4.0 + from as f32, (column - from) as f32, ROW - 1.0), text_color.opacity(0.55)));
                        start = None;
                    }
                    _ => {}
                }
            }
        }
        // The part of the file that is on screen.
        window.paint_quad(fill(strip(top(visible.start), 1.0, WIDTH - 1.0, visible.len() as f32 * ROW), text_color.opacity(0.12)));

        let line_at = move |y: Pixels| ((f32::from(y - bounds.origin.y) + shift) / ROW).max(0.0) as usize;
        let (target, held) = (state.clone(), dragging.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
            if phase.bubble() && event.button == MouseButton::Left && bounds.contains(&event.position) {
                held.set(true);
                show_line(&target, line_at(event.position.y).min(total.saturating_sub(1)), cx);
                cx.stop_propagation();
            }
        });
        let (target, held) = (state.clone(), dragging.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
            if phase.bubble() && held.get() {
                if event.dragging() {
                    show_line(&target, line_at(event.position.y).min(total.saturating_sub(1)), cx);
                } else {
                    held.set(false);
                }
            }
        });
        let held = dragging.clone();
        window.on_mouse_event(move |_: &MouseUpEvent, _, _, _| held.set(false));
        let target = state.clone();
        window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
            if phase.bubble() && bounds.contains(&event.position) && !(event.modifiers.control || event.modifiers.platform) {
                target.update(cx, |s, cx| {
                    let moved = event.delta.pixel_delta(s.line_height().unwrap_or(px(20.0))).y;
                    let at = s.scroll_offset();
                    s.set_scroll_offset(point(at.x, (at.y + moved).min(px(0.0))), cx);
                });
                cx.stop_propagation();
            }
        });
    };
    canvas(|_, _, _| (), paint).w(px(WIDTH)).h_full().flex_shrink_0()
}
