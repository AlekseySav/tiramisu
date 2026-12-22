use std::{io, num::NonZero};

use crossterm::{
    cursor::MoveTo,
    execute,
    style::{Print, ResetColor},
};

use serde::Deserialize;

use super::grid::Area;

/// Vertical placement of a widget's rendered rows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    #[default]
    Top,
    Bottom,
}

/// Composes widgets into a fixed-size virtual terminal.
pub struct Screen {
    term: vt100::Parser,
}

impl Screen {
    /// Create a blank screen, or return None for an empty terminal size.
    pub fn new(width: u16, height: u16) -> Option<Self> {
        let term = vt100::Parser::new(NonZero::new(height)?, NonZero::new(width)?, 0);
        Some(Self { term })
    }

    /// Render a widget in its own viewport and copy the rows into the screen.
    pub fn render(&mut self, source: &str, area: Area, align: Align) {
        let (height, width) = self.term.screen().size();
        if source.is_empty()
            || area.width > width.get().saturating_sub(area.x)
            || area.height > height.get().saturating_sub(area.y)
        {
            return;
        }

        let rows = render_in(source, area.width, area.height, align);
        let y = match align {
            Align::Top => area.y,
            Align::Bottom => area.y + area.height - rows.len() as u16,
        };
        for (row, line) in rows.into_iter().enumerate() {
            let offset = MoveTo(area.x, y + row as u16);
            self.term.process(format!("{offset}{line}").as_bytes());
        }
        self.term.process(ResetColor.to_string().as_bytes());
    }

    /// Position the cursor, clamping it to the visible screen.
    pub fn move_cursor(&mut self, x: i64, y: i64) {
        let (height, width) = self.term.screen().size();
        let x = x.clamp(0, i64::from(width.get() - 1)) as u16;
        let y = y.clamp(0, i64::from(height.get() - 1)) as u16;
        self.term.process(MoveTo(x, y).to_string().as_bytes());
    }

    /// Draw the composed frame to the terminal.
    pub fn flush(self) -> io::Result<()> {
        execute!(
            io::stdout().lock(),
            Print(self.term.screen().contents_formatted())
        )
    }
}

fn render_in(source: &str, width: u16, height: u16, align: Align) -> Vec<String> {
    let (Some(width), Some(height)) = (NonZero::new(width), NonZero::new(height)) else {
        return Vec::new();
    };

    let mut terminal = vt100::Parser::new(height, width, 0);
    for (index, line) in source.lines().enumerate() {
        if index > 0 {
            terminal.process(b"\r\n");
        }
        terminal.process(line.as_bytes());
    }

    let screen = terminal.screen();
    let rows = match align {
        Align::Top => height.get(),
        Align::Bottom => screen.cursor_position().0 + 1,
    };
    let capture = screen.contents_formatted_basic();
    vt100::capture::basic_formatted_rows(&capture, width.get())
        .take(usize::from(rows))
        .map(str::to_owned)
        .collect()
}

////////////////////////////////////////////////////////////////////////////////

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composes_wrapped_widgets_at_their_offsets() {
        let mut screen = Screen::new(6, 2).unwrap();
        screen.render(
            "\x1b[1mabcdef",
            Area {
                x: 0,
                y: 0,
                width: 3,
                height: 2,
            },
            Align::Top,
        );
        screen.render(
            "X",
            Area {
                x: 3,
                y: 0,
                width: 3,
                height: 2,
            },
            Align::Top,
        );

        let screen = screen.term.screen();
        assert_eq!(screen.contents(), "abcX\ndef");
        assert!(screen.cell(1, 0).unwrap().bold());
        assert!(!screen.cell(0, 3).unwrap().bold());
    }
    #[test]
    fn aligns_wrapped_messages_to_the_bottom_of_their_area() {
        let mut screen = Screen::new(8, 6).unwrap();
        screen.render(
            "abcdef\ngh\n",
            Area {
                x: 2,
                y: 1,
                width: 4,
                height: 4,
            },
            Align::Bottom,
        );

        let screen = screen.term.screen();
        assert_eq!(screen.contents(), "\n\n  abcd\n  ef\n  gh");
    }
    #[test]
    fn cursor_position_is_kept_in_the_screen() {
        let mut screen = Screen::new(8, 4).unwrap();
        screen.move_cursor(20, 3);

        let frame = screen.term.screen().contents_formatted();
        let mut terminal =
            vt100::Parser::new(NonZero::new(4).unwrap(), NonZero::new(8).unwrap(), 0);
        terminal.process(frame.as_bytes());
        assert_eq!(terminal.screen().cursor_position(), (3, 7));
    }
}
