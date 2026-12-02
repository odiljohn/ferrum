use alacritty_terminal::{
    Term,
    event::{Event, EventListener},
    grid::{Dimensions, Scroll},
    index::{Column, Line},
    term::{Config, TermMode, cell::Flags},
    vte::ansi::{Color, CursorShape, NamedColor, Processor},
};
use gpui::{HighlightStyle, Keystroke, StyledText, rgb};
use tokio::sync::{mpsc, oneshot};

use crate::ssh::TerminalInput;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Viewport {
    pub cols: usize,
    pub rows: usize,
}

impl Dimensions for Viewport {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

impl Viewport {
    pub fn fit(width: f32, height: f32) -> Self {
        Self {
            cols: ((width / 7.83) as usize).clamp(20, 300),
            rows: ((height / 19.0) as usize).clamp(5, 100),
        }
    }
}

struct Reply(mpsc::Sender<TerminalInput>);

impl EventListener for Reply {
    fn send_event(&self, event: Event) {
        // Remote OSC clipboard reads and writes are deliberately ignored.
        if let Event::PtyWrite(text) = event {
            let _ = self.0.try_send(TerminalInput::Bytes(text.into_bytes()));
        }
    }
}

pub struct Shell {
    pub id: u64,
    pub label: String,
    pub exit: Option<String>,
    _stop: oneshot::Sender<()>,
    input: mpsc::Sender<TerminalInput>,
    viewport: Viewport,
    term: Term<Reply>,
    parser: Processor,
}

impl Shell {
    pub fn new(
        id: u64,
        viewport: Viewport,
        input: mpsc::Sender<TerminalInput>,
        stop: oneshot::Sender<()>,
    ) -> Self {
        Self {
            id,
            label: format!("Shell {id}"),
            exit: None,
            _stop: stop,
            term: Term::new(Config::default(), &viewport, Reply(input.clone())),
            input,
            viewport,
            parser: Processor::new(),
        }
    }

    pub fn feed(&mut self, data: &[u8]) {
        self.parser.advance(&mut self.term, data);
    }

    pub fn resize(&mut self, viewport: Viewport) {
        if self.viewport != viewport
            && (self.exit.is_some()
                || self
                    .input
                    .try_send(TerminalInput::Resize(
                        viewport.cols as u32,
                        viewport.rows as u32,
                    ))
                    .is_ok())
        {
            self.viewport = viewport;
            self.term.resize(viewport);
        }
    }

    pub fn scroll(&mut self, lines: i32) {
        self.term.scroll_display(Scroll::Delta(lines));
    }

    pub fn key(&mut self, key: &Keystroke) -> bool {
        if self.exit.is_some() || key.modifiers.platform {
            return false;
        }
        let app_cursor = self.term.mode().contains(TermMode::APP_CURSOR);
        let arrows = if app_cursor { "\x1bO" } else { "\x1b[" };
        let mut text = if key.modifiers.control
            && let Some(ch) = key.key.as_bytes().first().copied()
            && key.key.len() == 1
            && (b'@'..=b'_').contains(&ch.to_ascii_uppercase())
        {
            char::from(ch.to_ascii_uppercase() & 0x1f).to_string()
        } else {
            match key.key.as_str() {
                "enter" => "\r".into(),
                "backspace" => "\x7f".into(),
                "tab" if key.modifiers.shift => "\x1b[Z".into(),
                "tab" => "\t".into(),
                "escape" => "\x1b".into(),
                "up" => format!("{arrows}A"),
                "down" => format!("{arrows}B"),
                "right" => format!("{arrows}C"),
                "left" => format!("{arrows}D"),
                "home" => format!("{arrows}H"),
                "end" => format!("{arrows}F"),
                "delete" => "\x1b[3~".into(),
                "pageup" => "\x1b[5~".into(),
                "pagedown" => "\x1b[6~".into(),
                "f1" => "\x1bOP".into(),
                "f2" => "\x1bOQ".into(),
                "f3" => "\x1bOR".into(),
                "f4" => "\x1bOS".into(),
                _ => match &key.key_char {
                    Some(text) => text.to_string(),
                    None => return false,
                },
            }
        };
        if key.modifiers.alt && text.len() == 1 {
            text.insert(0, '\x1b');
        }
        self.send(text)
    }

    pub fn paste(&mut self, text: &str) -> bool {
        if text.len() > 1024 * 1024 {
            return false;
        }
        let clean = text.replace(['\x1b', '\x00'], "");
        let text = if self.term.mode().contains(TermMode::BRACKETED_PASTE) {
            format!("\x1b[200~{clean}\x1b[201~")
        } else {
            clean.replace("\r\n", "\r").replace('\n', "\r")
        };
        self.send(text)
    }

    fn send(&mut self, text: String) -> bool {
        if self
            .input
            .try_send(TerminalInput::Bytes(text.into_bytes()))
            .is_ok()
        {
            self.term.scroll_display(Scroll::Bottom);
            true
        } else {
            false
        }
    }

    pub fn lines(&self) -> impl Iterator<Item = StyledText> + '_ {
        let grid = self.term.grid();
        let offset = grid.display_offset() as i32;
        let content = self.term.renderable_content();
        let cursor = content.cursor;
        let palette = content.colors;
        (0..self.viewport.rows).map(move |line| {
            let line = Line(line as i32 - offset);
            let mut text = String::new();
            let mut highlights = Vec::new();
            for col in 0..self.viewport.cols {
                let cell = &grid[line][Column(col)];
                if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                    continue;
                }
                let start = text.len();
                text.push(if cell.c == ' ' || cell.flags.contains(Flags::HIDDEN) {
                    '\u{00a0}'
                } else {
                    cell.c
                });
                if let Some(chars) = cell.zerowidth()
                    && !cell.flags.contains(Flags::HIDDEN)
                {
                    text.extend(chars);
                }
                let mut fg = color(cell.fg, palette);
                let mut bg = color(cell.bg, palette);
                let cursor_here = offset == 0
                    && self.exit.is_none()
                    && cursor.shape != CursorShape::Hidden
                    && cursor.point.line == line
                    && cursor.point.column.0 == col;
                if cursor_here {
                    fg = 0x0c120f;
                    bg = 0x95e9b4;
                } else if cell.flags.contains(Flags::INVERSE) {
                    std::mem::swap(&mut fg, &mut bg);
                }
                if fg != 0xdce8df || bg != 0x0c120f {
                    let style = HighlightStyle {
                        color: Some(rgb(fg).into()),
                        background_color: (bg != 0x0c120f).then(|| rgb(bg).into()),
                        ..Default::default()
                    };
                    highlights.push((start..text.len(), style));
                }
            }
            StyledText::new(text).with_highlights(highlights)
        })
    }
}

fn color(color: Color, colors: &alacritty_terminal::term::color::Colors) -> u32 {
    let index = match color {
        Color::Spec(rgb) => {
            return u32::from(rgb.r) << 16 | u32::from(rgb.g) << 8 | u32::from(rgb.b);
        }
        Color::Indexed(index) => index as usize,
        Color::Named(name) => name as usize,
    };
    if let Some(rgb) = colors[index] {
        return u32::from(rgb.r) << 16 | u32::from(rgb.g) << 8 | u32::from(rgb.b);
    }
    const ANSI: [u32; 16] = [
        0x25362d, 0xf37879, 0x91dda3, 0xe5c57a, 0x89aef4, 0xca9bf3, 0x7dd7cf, 0xdce8df, 0x607369,
        0xf9a0a0, 0xb2edbf, 0xf2dda0, 0xa5c5fd, 0xdec0fb, 0xacf0e7, 0xf2faf4,
    ];
    match index {
        0..=15 => ANSI[index],
        16..=231 => {
            const CUBE: [u32; 6] = [0, 95, 135, 175, 215, 255];
            let n = index - 16;
            CUBE[n / 36] << 16 | CUBE[(n / 6) % 6] << 8 | CUBE[n % 6]
        }
        232..=255 => ((index as u32 - 232) * 10 + 8) * 0x010101,
        n if n == NamedColor::Background as usize => 0x0c120f,
        _ => 0xdce8df,
    }
}
