//! terminal emulator (vt100)
use futures::{StreamExt, channel::mpsc};
use gpui::prelude::*;
use gpui::*;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::{
    io::{Read, Write},
    path::Path,
};

actions!(terminal, [SendTab, SendBackTab]);

pub struct Terminal {
    parser: vt100::Parser,
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    pub focus: FocusHandle,
    scroll: usize,
    size: (u16, u16),
    grid: (Point<Pixels>, Pixels, Pixels),
    selection: Option<((u16, u16), (u16, u16))>,
    pub font: SharedString,
    pub font_size: f32,
}

impl Terminal {
    pub fn create<T>(
        root: &Path,
        font: SharedString,
        font_size: f32,
        cx: &mut Context<T>,
    ) -> Result<Entity<Self>, String> {
        let fail = |e: &dyn std::fmt::Display| e.to_string();
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 12,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| fail(&e))?;
        let mut command = CommandBuilder::new_default_prog();
        command.cwd(root);
        command.env("TERM", "xterm-256color");
        let child = pair.slave.spawn_command(command).map_err(|e| fail(&e))?;
        let mut reader = pair.master.try_clone_reader().map_err(|e| fail(&e))?;
        let writer = pair.master.take_writer().map_err(|e| fail(&e))?;
        let (send, mut receive) = mpsc::channel::<Vec<u8>>(64);
        std::thread::spawn(move || {
            let mut send = send;
            let mut buffer = [0; 8192];
            while let Ok(n @ 1..) = reader.read(&mut buffer) {
                if futures::executor::block_on(futures::SinkExt::send(
                    &mut send,
                    buffer[..n].to_vec(),
                ))
                .is_err()
                {
                    break;
                }
            }
        });
        Ok(cx.new(|cx: &mut Context<Self>| {
            cx.spawn(async move |this, cx| {
                while let Some(first) = receive.next().await {
                    let mut bytes = first;
                    while let Ok(more) = receive.try_recv() {
                        bytes.extend(more);
                        if bytes.len() > 256 * 1024 {
                            break;
                        }
                    }
                    let alive = this.update(cx, |this: &mut Self, cx| {
                        this.parser.process(&bytes);
                        if bytes.windows(4).any(|w| w == b"\x1b[6n") {
                            let (row, column) = this.parser.screen().cursor_position();
                            this.write(format!("\x1b[{};{}R", row + 1, column + 1).as_bytes());
                        }
                        cx.notify();
                    });
                    if alive.is_err() {
                        break;
                    }
                }
            })
            .detach();
            Self {
                parser: vt100::Parser::new(12, 80, 5000),
                writer,
                master: pair.master,
                child,
                focus: cx.focus_handle(),
                scroll: 0,
                size: (12, 80),
                grid: (Point::default(), px(8.0), px(16.0)),
                selection: None,
                font,
                font_size,
            }
        }))
    }

    fn write(&mut self, bytes: &[u8]) {
        let _ = self
            .writer
            .write_all(bytes)
            .and_then(|_| self.writer.flush());
    }

    pub fn send_line(&mut self, line: &str) {
        self.write(format!("{line}\r").as_bytes());
    }

    fn resize(&mut self, rows: u16, cols: u16, cx: &mut Context<Self>) {
        if self.size != (rows, cols) {
            self.size = (rows, cols);
            self.parser.screen_mut().set_size(rows, cols);
            let _ = self.master.resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            });
            cx.notify();
        }
    }

    fn cell_at(&self, position: Point<Pixels>) -> (u16, u16) {
        let (origin, width, line) = self.grid;
        let at = |distance: Pixels, step: Pixels, count: u16| {
            ((f32::from(distance) / f32::from(step)).max(0.0) as u16).min(count.saturating_sub(1))
        };
        (
            at(position.y - origin.y, line, self.size.0),
            at(position.x - origin.x, width, self.size.1),
        )
    }

    fn selected(&self) -> Option<((u16, u16), (u16, u16))> {
        self.selection
            .filter(|(a, b)| a != b)
            .map(|(a, b)| (a.min(b), a.max(b)))
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let m = key.modifiers;
        if m.platform && key.key != "v" && key.key != "c"
            || m.control && (key.key == "j" || key.key == "`" || m.shift && key.key == "p")
        {
            return;
        }
        if key.key == "c" && (m.platform || m.control && m.shift) {
            if let Some((start, end)) = self.selected() {
                let text =
                    self.parser
                        .screen()
                        .contents_between(start.0, start.1, end.0, end.1 + 1);
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            return cx.stop_propagation();
        }
        let arrow = |c: char| {
            format!(
                "\x1b{}{c}",
                if self.parser.screen().application_cursor() {
                    'O'
                } else {
                    '['
                }
            )
        };
        let text = match key.key.as_str() {
            "v" if m.platform || m.control && m.shift => cx
                .read_from_clipboard()
                .and_then(|c| c.text())
                .map(|t| {
                    if self.parser.screen().bracketed_paste() {
                        format!("\x1b[200~{t}\x1b[201~")
                    } else {
                        t.replace('\n', "\r")
                    }
                })
                .unwrap_or_default(),
            "enter" => "\r".into(),
            "backspace" => "\x7f".into(),
            "escape" => "\x1b".into(),
            "up" => arrow('A'),
            "down" => arrow('B'),
            "right" => arrow('C'),
            "left" => arrow('D'),
            "home" => arrow('H'),
            "end" => arrow('F'),
            "delete" => "\x1b[3~".into(),
            "pageup" => "\x1b[5~".into(),
            "pagedown" => "\x1b[6~".into(),
            "space" if m.control => "\0".into(),
            k if m.control && !m.alt && k.len() == 1 => {
                ((k.as_bytes()[0] & 0x1f) as char).to_string()
            }
            k if m.alt && !m.control && k.len() == 1 => format!("\x1b{k}"),
            _ => key.key_char.clone().unwrap_or_default(),
        };
        if !text.is_empty() {
            self.scroll = 0;
            self.selection = None;
            self.parser.screen_mut().set_scrollback(0);
            self.write(text.as_bytes());
            cx.stop_propagation();
            cx.notify();
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn color(color: vt100::Color) -> Option<Hsla> {
    const BASE: [u32; 16] = [
        0x3b4252, 0xe5646e, 0x7fbf7f, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xc8ccd4, 0x6b7280,
        0xff7b85, 0x98d998, 0xffd68a, 0x82c4ff, 0xd99cf0, 0x7fd6e0, 0xffffff,
    ];
    let value = match color {
        vt100::Color::Default => return None,
        vt100::Color::Rgb(r, g, b) => u32::from_be_bytes([0, r, g, b]),
        vt100::Color::Idx(i @ 0..16) => BASE[i as usize],
        vt100::Color::Idx(i @ 16..232) => {
            let i = i - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            u32::from_be_bytes([0, level(i / 36), level(i / 6 % 6), level(i % 6)])
        }
        vt100::Color::Idx(i) => u32::from(8 + (i - 232) * 10) * 0x010101,
    };
    Some(rgb(value).into())
}

impl Render for Terminal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let font_size = px(self.font_size);
        let line = px((self.font_size * 1.35).round());
        let id = window.text_system().resolve_font(&font(self.font.clone()));
        let width = window
            .text_system()
            .advance(id, font_size, 'm')
            .map_or(font_size * 0.6, |a| a.width);
        let (foreground, background) = {
            let t = gpui_component::theme::ActiveTheme::theme(&**cx);
            (t.colors.foreground, t.colors.background)
        };
        let focused = self.focus.is_focused(window);
        let selection = self.selected();
        let screen = self.parser.screen();
        let (rows, cols) = screen.size();
        let cursor = (focused && self.scroll == 0 && !screen.hide_cursor())
            .then(|| screen.cursor_position());
        let lines: Vec<_> = (0..rows)
            .map(|row| {
                let mut text = String::new();
                let mut styles: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
                for column in 0..cols {
                    let Some(cell) = screen.cell(row, column) else {
                        continue;
                    };
                    if cell.is_wide_continuation() {
                        continue;
                    }
                    let start = text.len();
                    text.push_str(if cell.has_contents() {
                        cell.contents()
                    } else {
                        " "
                    });
                    let (mut fg, mut bg) = (color(cell.fgcolor()), color(cell.bgcolor()));
                    let marked = selection.is_some_and(|(a, b)| (a..=b).contains(&(row, column)));
                    if cell.inverse() != (cursor == Some((row, column))) || marked {
                        (fg, bg) = (
                            Some(bg.unwrap_or(background)),
                            Some(fg.unwrap_or(foreground)),
                        );
                    }
                    let style = HighlightStyle {
                        color: fg,
                        background_color: bg,
                        font_weight: cell.bold().then_some(FontWeight::BOLD),
                        ..Default::default()
                    };
                    match styles.last_mut() {
                        Some((range, last)) if *last == style && range.end == start => {
                            range.end = text.len()
                        }
                        _ if style != HighlightStyle::default() => {
                            styles.push((start..text.len(), style))
                        }
                        _ => {}
                    }
                }
                div()
                    .h(line)
                    .whitespace_nowrap()
                    .child(StyledText::new(text).with_highlights(styles))
            })
            .collect();
        let this = cx.entity();
        div()
            .key_context("Terminal")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(|this, _: &SendTab, _, _| this.write(b"\t")))
            .on_action(cx.listener(|this, _: &SendBackTab, _, _| this.write(b"\x1b[Z")))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if let (true, Some((start, _))) = (event.dragging(), this.selection) {
                    this.selection = Some((start, this.cell_at(event.position)));
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    let cell = this.cell_at(event.position);
                    this.selection = Some((cell, cell));
                    this.focus.focus(window, cx);
                    cx.notify();
                }),
            )
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                let moved = f32::from(event.delta.pixel_delta(line).y) / f32::from(line);
                let wanted =
                    (this.scroll as f32 + moved.signum() * moved.abs().ceil()).max(0.0) as usize;
                this.selection = None;
                this.parser.screen_mut().set_scrollback(wanted);
                this.scroll = this.parser.screen().scrollback();
                cx.stop_propagation();
                cx.notify();
            }))
            .size_full()
            .relative()
            .overflow_hidden()
            .px(px(8.0))
            .font_family(self.font.clone())
            .text_size(font_size)
            .line_height(line)
            .child(
                canvas(
                    move |bounds, _, cx| {
                        let cols = ((bounds.size.width - px(16.0)) / width).max(2.0) as u16;
                        let rows = (bounds.size.height / line).max(1.0) as u16;
                        this.update(cx, |this, cx| {
                            this.grid = (
                                point(bounds.origin.x + px(8.0), bounds.origin.y),
                                width,
                                line,
                            );
                            this.resize(rows, cols, cx);
                        });
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .children(lines)
    }
}
