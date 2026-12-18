//! Terminal snapshot spike probe (task 2.1, design §7).
//!
//! Feeds a recorded PTY byte stream into one candidate emulator and prints a
//! snapshot (escape sequences) that, written into a fresh terminal of the same
//! size, should rebuild the same screen. `contract/terminal/compare.mjs` replays
//! it into `@xterm/headless` and scores it against the Node serializer.
//!
//! Usage: `snapshot_probe <vt100|vt100-native|alacritty|wezterm> <cols> <rows> <input.bin>`
//!
//! `vt100-native` prints vt100's own `state_formatted()` (visible screen only);
//! the other three go through one shared model and serializer below, so the
//! scores compare what each emulator *stores*, not three serializers.

use std::fmt::Write as _;
use std::io::Write as _;
use std::num::NonZeroU16;
use std::process::ExitCode;

/// Scrollback kept by the mirror; the same as the Node mirror in `ptyHost.ts`.
const SCROLLBACK: usize = 5000;
/// Leaves the alternate screen so the hidden normal buffer can be read (one-shot probe only).
const EXIT_ALT: &[u8] = b"\x1b[?1049l";
const USAGE: &str =
    "usage: snapshot_probe <vt100|vt100-native|alacritty|wezterm> <cols> <rows> <input.bin>";

const BOLD: u16 = 1;
const DIM: u16 = 1 << 1;
const ITALIC: u16 = 1 << 2;
const UNDERLINE: u16 = 1 << 3;
const BLINK: u16 = 1 << 4;
const INVERSE: u16 = 1 << 5;
const INVISIBLE: u16 = 1 << 6;
const STRIKE: u16 = 1 << 7;
const OVERLINE: u16 = 1 << 8;
/// Attribute flag to its SGR "on" parameter.
const FLAG_SGR: [(u16, u8); 9] = [
    (BOLD, 1),
    (DIM, 2),
    (ITALIC, 3),
    (UNDERLINE, 4),
    (BLINK, 5),
    (INVERSE, 7),
    (INVISIBLE, 8),
    (STRIKE, 9),
    (OVERLINE, 53),
];

/// Cell colour as the snapshot needs it: default, palette index or 24-bit.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Color {
    #[default]
    Default,
    Idx(u8),
    Rgb(u8, u8, u8),
}

/// SGR state of a cell or of the pen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
struct Attrs {
    fg: Color,
    bg: Color,
    flags: u16,
}

/// One grid cell; empty text is a blank, width 0 is the right half of a wide char.
/// `link` is the OSC 8 hyperlink URI the cell belongs to.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
struct Cell {
    text: String,
    width: u8,
    attrs: Attrs,
    link: Option<String>,
}

impl Cell {
    fn blank() -> Self {
        Self {
            text: String::new(),
            width: 1,
            ..Self::default()
        }
    }

    fn is_blank(&self) -> bool {
        self.text.is_empty()
            && self.width == 1
            && self.attrs == Attrs::default()
            && self.link.is_none()
    }
}

/// A URI is written back inside an escape sequence, so one carrying control
/// characters (which could end that sequence early) is dropped.
fn safe_link(uri: &str) -> Option<String> {
    (!uri.chars().any(char::is_control)).then(|| uri.to_owned())
}

/// One grid row; `wrapped` means the row continues onto the next one.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
struct Row {
    cells: Vec<Cell>,
    wrapped: bool,
}

/// A buffer: scrollback rows first, then the viewport (the last `height` rows).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
struct Screen {
    rows: Vec<Row>,
    cursor_row: usize,
    cursor_col: usize,
    pending_wrap: bool,
}

/// Everything a late-attaching client needs to rebuild the terminal.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
struct Snapshot {
    width: u16,
    height: u16,
    normal: Screen,
    alt: Option<Screen>,
    pen: Attrs,
    dec_set: Vec<u16>,
    dec_reset: Vec<u16>,
    ansi_set: Vec<u16>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Candidate {
    Vt100,
    Alacritty,
    Wezterm,
}

impl Candidate {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "vt100" => Some(Self::Vt100),
            "alacritty" => Some(Self::Alacritty),
            "wezterm" => Some(Self::Wezterm),
            _ => None,
        }
    }
}

/// Emulators store a typed space and a never-written cell differently (alacritty
/// even keeps a literal tab in the cell a tab started from); xterm.js renders
/// them all the same, so the model folds them into one blank.
fn cell_text(text: &str) -> String {
    if text == " " || text == "\t" {
        String::new()
    } else {
        text.to_owned()
    }
}

fn capture(candidate: Candidate, width: u16, height: u16, input: &[u8]) -> Snapshot {
    match candidate {
        Candidate::Vt100 => vt100_probe::capture(width, height, input),
        Candidate::Alacritty => alacritty_probe::capture(width, height, input),
        Candidate::Wezterm => wezterm_probe::capture(width, height, input),
    }
}

/// Writes a snapshot as escape sequences for a fresh terminal of the same size,
/// the way `@xterm/addon-serialize` does: normal buffer (with scrollback), then
/// the alternate screen if it is active, then modes, cursor and pen.
fn serialize(snapshot: &Snapshot) -> String {
    let mut writer = Writer {
        out: String::new(),
        pen: Attrs::default(),
        link: None,
        width: usize::from(snapshot.width),
        height: usize::from(snapshot.height),
    };
    writer.screen(&snapshot.normal);
    if let Some(alt) = &snapshot.alt {
        writer.out.push_str("\x1b[?1049h\x1b[H");
        writer.screen(alt);
    }
    writer.set_link(None);
    for mode in &snapshot.dec_set {
        let _ = write!(writer.out, "\x1b[?{mode}h");
    }
    for mode in &snapshot.dec_reset {
        let _ = write!(writer.out, "\x1b[?{mode}l");
    }
    for mode in &snapshot.ansi_set {
        let _ = write!(writer.out, "\x1b[{mode}h");
    }
    // Origin mode homes the cursor, so the active cursor is placed after the modes.
    writer.cursor(snapshot.alt.as_ref().unwrap_or(&snapshot.normal));
    writer.set_link(None);
    writer.set_pen(snapshot.pen);
    writer.out
}

struct Writer {
    out: String,
    pen: Attrs,
    link: Option<String>,
    width: usize,
    height: usize,
}

impl Writer {
    fn screen(&mut self, screen: &Screen) {
        let has_history = screen.rows.len() > self.height;
        // With scrollback every row is written so the viewport lands on the last
        // `height` rows; without it, trailing blank rows are left out.
        let count = if has_history {
            screen.rows.len()
        } else {
            screen
                .rows
                .iter()
                .rposition(|row| row.cells.iter().any(|c| !c.is_blank()))
                .map_or(0, |i| i + 1)
        };
        let mut wrapped_into = false;
        for (index, row) in screen.rows[..count].iter().enumerate() {
            let last = index + 1 == count;
            let continues = row.wrapped && !last;
            self.row(row, continues, wrapped_into);
            wrapped_into = continues;
            if !last && !continues {
                // Reset first: a coloured pen would paint the scrolled-in line (BCE).
                self.set_pen(Attrs::default());
                self.out.push_str("\r\n");
            }
        }
        self.cursor(screen);
    }

    /// `full` writes every column so the next character soft-wraps, which is how
    /// the fresh terminal learns that the row continues. `wrapped_into` means the
    /// row above was written full: at least one cell must be printed here, or the
    /// pending wrap is never taken and the next CR LF stays one row short.
    fn row(&mut self, row: &Row, full: bool, wrapped_into: bool) {
        let end = if full {
            row.cells.len()
        } else {
            let content = row
                .cells
                .iter()
                .rposition(|c| !c.is_blank())
                .map_or(0, |i| i + 1);
            content.max(usize::from(wrapped_into)).min(row.cells.len())
        };
        for cell in &row.cells[..end] {
            if cell.width == 0 {
                continue;
            }
            self.print(cell);
        }
    }

    fn print(&mut self, cell: &Cell) {
        self.set_link(cell.link.as_deref());
        self.set_pen(cell.attrs);
        self.out.push_str(if cell.text.is_empty() {
            " "
        } else {
            &cell.text
        });
    }

    fn set_link(&mut self, link: Option<&str>) {
        if self.link.as_deref() == link {
            return;
        }
        let _ = write!(self.out, "\x1b]8;;{}\x1b\\", link.unwrap_or_default());
        self.link = link.map(str::to_owned);
    }

    fn cursor(&mut self, screen: &Screen) {
        let row = screen.cursor_row + 1;
        if !screen.pending_wrap {
            let _ = write!(self.out, "\x1b[{row};{}H", screen.cursor_col + 1);
            return;
        }
        // A cursor parked past the last column cannot be addressed; reprinting the
        // last cell leaves the terminal in the same pending-wrap state.
        let _ = write!(self.out, "\x1b[{row};{}H", self.width);
        let viewport_row = screen.rows.len().saturating_sub(self.height) + screen.cursor_row;
        let last = screen
            .rows
            .get(viewport_row)
            .and_then(|r| r.cells.last())
            .filter(|c| c.width == 1);
        if let Some(cell) = last {
            self.print(cell);
        }
    }

    fn set_pen(&mut self, attrs: Attrs) {
        if attrs == self.pen {
            return;
        }
        self.out.push_str("\x1b[0");
        for (flag, code) in FLAG_SGR {
            if attrs.flags & flag != 0 {
                let _ = write!(self.out, ";{code}");
            }
        }
        push_color(&mut self.out, attrs.fg, [30, 90, 38]);
        push_color(&mut self.out, attrs.bg, [40, 100, 48]);
        self.out.push('m');
        self.pen = attrs;
    }
}

/// `codes` = [base for 0-7, base for 8-15, extended (38/48)].
fn push_color(out: &mut String, color: Color, codes: [u8; 3]) {
    let [base, bright, extended] = codes;
    let _ = match color {
        Color::Default => Ok(()),
        Color::Idx(i) if i < 8 => write!(out, ";{}", u16::from(base) + u16::from(i)),
        Color::Idx(i) if i < 16 => write!(out, ";{}", u16::from(bright) + u16::from(i) - 8),
        Color::Idx(i) => write!(out, ";{extended};5;{i}"),
        Color::Rgb(r, g, b) => write!(out, ";{extended};2;{r};{g};{b}"),
    };
}

mod vt100_probe {
    use super::{
        Attrs, BOLD, Cell, Color, DIM, EXIT_ALT, INVERSE, ITALIC, NonZeroU16, Row, SCROLLBACK,
        Screen, Snapshot, UNDERLINE, cell_text,
    };

    fn parser(width: u16, height: u16) -> vt100::Parser {
        let rows = NonZeroU16::new(height).unwrap_or(NonZeroU16::MIN);
        let cols = NonZeroU16::new(width).unwrap_or(NonZeroU16::MIN);
        vt100::Parser::new(rows, cols, SCROLLBACK)
    }

    pub(super) fn capture(width: u16, height: u16, input: &[u8]) -> Snapshot {
        let mut parser = parser(width, height);
        parser.process(input);
        let mut snapshot = Snapshot {
            width,
            height,
            ..Snapshot::default()
        };
        modes(parser.screen(), &mut snapshot);
        if parser.screen().alternate_screen() {
            snapshot.alt = Some(screen(parser.screen_mut(), width, height));
            parser.process(EXIT_ALT);
        }
        snapshot.normal = screen(parser.screen_mut(), width, height);
        snapshot
    }

    /// vt100's own formatter: visible screen and input modes only, no scrollback.
    pub(super) fn native(width: u16, height: u16, input: &[u8]) -> String {
        let mut parser = parser(width, height);
        parser.process(input);
        let alt = if parser.screen().alternate_screen() {
            "\x1b[?1049h"
        } else {
            ""
        };
        format!("{alt}{}", parser.screen().state_formatted())
    }

    fn screen(screen: &mut vt100::Screen, width: u16, height: u16) -> Screen {
        let history = screen.scrollback_len();
        let mut rows = Vec::with_capacity(history + usize::from(height));
        // Scrolling back by k puts history row (len - k) on the top visible row.
        for offset in (1..=history).rev() {
            screen.set_scrollback(offset);
            rows.push(row(screen, 0, width));
        }
        screen.set_scrollback(0);
        rows.extend((0..height).map(|r| row(screen, r, width)));
        let (cursor_row, cursor_col) = screen.cursor_position();
        Screen {
            rows,
            cursor_row: usize::from(cursor_row),
            cursor_col: usize::from(cursor_col.min(width.saturating_sub(1))),
            pending_wrap: cursor_col >= width,
        }
    }

    fn row(screen: &vt100::Screen, r: u16, width: u16) -> Row {
        let cells = (0..width)
            .map(|c| screen.cell(r, c).map_or_else(Cell::blank, cell))
            .collect();
        Row {
            cells,
            wrapped: screen.row_wrapped(r),
        }
    }

    fn cell(cell: &vt100::Cell) -> Cell {
        let width = if cell.is_wide_continuation() {
            0
        } else if cell.is_wide() {
            2
        } else {
            1
        };
        let flags = [
            (cell.bold(), BOLD),
            (cell.dim(), DIM),
            (cell.italic(), ITALIC),
            (cell.underline(), UNDERLINE),
            (cell.inverse(), INVERSE),
        ]
        .iter()
        .filter(|(on, _)| *on)
        .fold(0, |acc, (_, flag)| acc | flag);
        Cell {
            text: cell_text(cell.contents()),
            width,
            attrs: Attrs {
                fg: color(cell.fgcolor()),
                bg: color(cell.bgcolor()),
                flags,
            },
            // vt100 does not parse OSC 8.
            link: None,
        }
    }

    fn color(color: vt100::Color) -> Color {
        match color {
            vt100::Color::Default => Color::Default,
            vt100::Color::Idx(i) => Color::Idx(i),
            vt100::Color::Rgb(r, g, b) => Color::Rgb(r, g, b),
        }
    }

    fn modes(screen: &vt100::Screen, snapshot: &mut Snapshot) {
        let flags = [
            (screen.bold(), BOLD),
            (screen.dim(), DIM),
            (screen.italic(), ITALIC),
            (screen.underline(), UNDERLINE),
            (screen.inverse(), INVERSE),
        ];
        let pen_flags = flags
            .iter()
            .filter(|(on, _)| *on)
            .fold(0, |acc, (_, flag)| acc | flag);
        snapshot.pen = Attrs {
            fg: color(screen.fgcolor()),
            bg: color(screen.bgcolor()),
            flags: pen_flags,
        };
        let set = [
            (screen.application_cursor(), 1),
            (screen.application_keypad(), 66),
            (screen.bracketed_paste(), 2004),
        ];
        snapshot
            .dec_set
            .extend(set.iter().filter(|(on, _)| *on).map(|(_, mode)| *mode));
        let mouse = match screen.mouse_protocol_mode() {
            vt100::MouseProtocolMode::None => None,
            vt100::MouseProtocolMode::Press => Some(9),
            vt100::MouseProtocolMode::PressRelease => Some(1000),
            vt100::MouseProtocolMode::ButtonMotion => Some(1002),
            vt100::MouseProtocolMode::AnyMotion => Some(1003),
        };
        snapshot.dec_set.extend(mouse);
        match screen.mouse_protocol_encoding() {
            vt100::MouseProtocolEncoding::Default => {}
            vt100::MouseProtocolEncoding::Utf8 => snapshot.dec_set.push(1005),
            vt100::MouseProtocolEncoding::Sgr => snapshot.dec_set.push(1006),
        }
        if screen.hide_cursor() {
            snapshot.dec_reset.push(25);
        }
    }
}

mod alacritty_probe {
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::grid::{Dimensions, Grid};
    use alacritty_terminal::index::{Column, Line};
    use alacritty_terminal::term::cell::{Cell as AlCell, Flags};
    use alacritty_terminal::term::test::TermSize;
    use alacritty_terminal::term::{Config, Term, TermMode};
    use alacritty_terminal::vte::ansi::{Color as AlColor, Processor};

    use super::{
        Attrs, BOLD, Cell, Color, DIM, EXIT_ALT, INVERSE, INVISIBLE, ITALIC, Row, SCROLLBACK,
        STRIKE, Screen, Snapshot, UNDERLINE, cell_text, safe_link,
    };

    pub(super) fn capture(width: u16, height: u16, input: &[u8]) -> Snapshot {
        let size = TermSize::new(usize::from(width), usize::from(height));
        let config = Config {
            scrolling_history: SCROLLBACK,
            ..Config::default()
        };
        let mut term = Term::new(config, &size, VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, input);
        let mode = *term.mode();
        let mut snapshot = Snapshot {
            width,
            height,
            pen: attrs(&term.grid().cursor.template),
            ..Snapshot::default()
        };
        modes(mode, &mut snapshot);
        if mode.contains(TermMode::ALT_SCREEN) {
            snapshot.alt = Some(screen(term.grid()));
            parser.advance(&mut term, EXIT_ALT);
        }
        snapshot.normal = screen(term.grid());
        snapshot
    }

    fn screen(grid: &Grid<AlCell>) -> Screen {
        let history = i32::try_from(grid.history_size()).unwrap_or(i32::MAX);
        let lines = i32::try_from(grid.screen_lines()).unwrap_or(i32::MAX);
        let columns = grid.columns();
        let rows = (-history..lines)
            .map(|line| {
                let row = &grid[Line(line)];
                let cells: Vec<Cell> = (0..columns).map(|c| cell(&row[Column(c)])).collect();
                let wrapped =
                    columns > 0 && row[Column(columns - 1)].flags.contains(Flags::WRAPLINE);
                Row { cells, wrapped }
            })
            .collect();
        let point = grid.cursor.point;
        Screen {
            rows,
            cursor_row: usize::try_from(point.line.0).unwrap_or(0),
            cursor_col: point.column.0,
            pending_wrap: grid.cursor.input_needs_wrap,
        }
    }

    fn cell(cell: &AlCell) -> Cell {
        let spacer = cell
            .flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
        let width = if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
            0
        } else if cell.flags.contains(Flags::WIDE_CHAR) {
            2
        } else {
            1
        };
        let mut text = String::new();
        if !spacer {
            text.push(cell.c);
            text.extend(cell.zerowidth().unwrap_or_default());
        }
        let link = cell.hyperlink().and_then(|h| safe_link(h.uri()));
        Cell {
            text: cell_text(&text),
            width,
            attrs: attrs(cell),
            link,
        }
    }

    fn attrs(cell: &AlCell) -> Attrs {
        let map = [
            (Flags::BOLD, BOLD),
            (Flags::DIM, DIM),
            (Flags::ITALIC, ITALIC),
            (Flags::ALL_UNDERLINES, UNDERLINE),
            (Flags::INVERSE, INVERSE),
            (Flags::HIDDEN, INVISIBLE),
            (Flags::STRIKEOUT, STRIKE),
        ];
        let flags = map
            .iter()
            .filter(|(f, _)| cell.flags.intersects(*f))
            .fold(0, |acc, (_, flag)| acc | flag);
        Attrs {
            fg: color(cell.fg),
            bg: color(cell.bg),
            flags,
        }
    }

    fn color(color: AlColor) -> Color {
        match color {
            // Named 0-15 are the ANSI palette; Foreground/Background and the rest mean "default".
            AlColor::Named(named) => u8::try_from(named as usize)
                .ok()
                .filter(|i| *i < 16)
                .map_or(Color::Default, Color::Idx),
            AlColor::Spec(rgb) => Color::Rgb(rgb.r, rgb.g, rgb.b),
            AlColor::Indexed(i) => Color::Idx(i),
        }
    }

    fn modes(mode: TermMode, snapshot: &mut Snapshot) {
        let mouse = if mode.contains(TermMode::MOUSE_MOTION) {
            TermMode::MOUSE_MOTION
        } else if mode.contains(TermMode::MOUSE_DRAG) {
            TermMode::MOUSE_DRAG
        } else {
            TermMode::MOUSE_REPORT_CLICK
        };
        let set = [
            (TermMode::APP_CURSOR, 1),
            (TermMode::APP_KEYPAD, 66),
            (TermMode::BRACKETED_PASTE, 2004),
            (TermMode::FOCUS_IN_OUT, 1004),
            (
                mouse,
                if mouse == TermMode::MOUSE_MOTION {
                    1003
                } else if mouse == TermMode::MOUSE_DRAG {
                    1002
                } else {
                    1000
                },
            ),
            (TermMode::SGR_MOUSE, 1006),
            (TermMode::ORIGIN, 6),
        ];
        snapshot.dec_set.extend(
            set.iter()
                .filter(|(m, _)| mode.contains(*m))
                .map(|(_, code)| *code),
        );
        if !mode.contains(TermMode::LINE_WRAP) {
            snapshot.dec_reset.push(7);
        }
        if !mode.contains(TermMode::SHOW_CURSOR) {
            snapshot.dec_reset.push(25);
        }
        if mode.contains(TermMode::INSERT) {
            snapshot.ansi_set.push(4);
        }
    }
}

mod wezterm_probe {
    use std::sync::Arc;

    use wezterm_surface::CursorVisibility;
    use wezterm_term::color::{ColorAttribute, ColorPalette};
    use wezterm_term::{
        Blink, CellAttributes, Intensity, Line, MouseEncoding, Terminal, TerminalConfiguration,
        TerminalSize, Underline,
    };

    use super::{
        Attrs, BLINK, BOLD, Cell, Color, DIM, EXIT_ALT, INVERSE, INVISIBLE, ITALIC, OVERLINE, Row,
        SCROLLBACK, STRIKE, Screen, Snapshot, UNDERLINE, cell_text, safe_link,
    };

    #[derive(Debug)]
    struct ProbeConfig;

    impl TerminalConfiguration for ProbeConfig {
        fn scrollback_size(&self) -> usize {
            SCROLLBACK
        }

        fn color_palette(&self) -> ColorPalette {
            ColorPalette::default()
        }
    }

    pub(super) fn capture(width: u16, height: u16, input: &[u8]) -> Snapshot {
        let size = TerminalSize {
            rows: usize::from(height),
            cols: usize::from(width),
            pixel_width: 0,
            pixel_height: 0,
            dpi: 0,
        };
        let mut term = Terminal::new(
            size,
            Arc::new(ProbeConfig),
            "snapshot_probe",
            "0",
            Box::new(std::io::sink()),
        );
        term.advance_bytes(input);
        let mut snapshot = Snapshot {
            width,
            height,
            pen: attrs(&term.pen()),
            ..Snapshot::default()
        };
        modes(&term, &mut snapshot);
        if term.is_alt_screen_active() {
            snapshot.alt = Some(screen(&term, width));
            term.advance_bytes(EXIT_ALT);
        }
        snapshot.normal = screen(&term, width);
        snapshot
    }

    fn screen(term: &Terminal, width: u16) -> Screen {
        let screen = term.screen();
        let lines = screen.lines_in_phys_range(0..screen.scrollback_rows());
        let rows = lines
            .iter()
            .map(|line| row(line, usize::from(width)))
            .collect();
        let cursor = term.cursor_pos();
        Screen {
            rows,
            cursor_row: usize::try_from(cursor.y).unwrap_or(0),
            cursor_col: cursor.x.min(usize::from(width).saturating_sub(1)),
            // wezterm keeps its wrap-next flag private, so a parked cursor is not visible here.
            pending_wrap: false,
        }
    }

    fn row(source: &Line, width: usize) -> Row {
        let mut cells = vec![Cell::blank(); width];
        for cell_ref in source.visible_cells() {
            let index = cell_ref.cell_index();
            if index >= width {
                continue;
            }
            let cell_width = u8::try_from(cell_ref.width().min(2)).unwrap_or(1);
            let attrs = attrs(cell_ref.attrs());
            let link = cell_ref
                .attrs()
                .hyperlink()
                .and_then(|h| safe_link(h.uri()));
            if cell_width == 2 && index + 1 < width {
                cells[index + 1] = Cell {
                    text: String::new(),
                    width: 0,
                    attrs,
                    link: link.clone(),
                };
            }
            cells[index] = Cell {
                text: cell_text(cell_ref.str()),
                width: cell_width,
                attrs,
                link,
            };
        }
        Row {
            cells,
            wrapped: source.last_cell_was_wrapped(),
        }
    }

    fn attrs(attrs: &CellAttributes) -> Attrs {
        let map = [
            (attrs.intensity() == Intensity::Bold, BOLD),
            (attrs.intensity() == Intensity::Half, DIM),
            (attrs.italic(), ITALIC),
            (attrs.underline() != Underline::None, UNDERLINE),
            (attrs.blink() != Blink::None, BLINK),
            (attrs.reverse(), INVERSE),
            (attrs.invisible(), INVISIBLE),
            (attrs.strikethrough(), STRIKE),
            (attrs.overline(), OVERLINE),
        ];
        let flags = map
            .iter()
            .filter(|(on, _)| *on)
            .fold(0, |acc, (_, flag)| acc | flag);
        Attrs {
            fg: color(attrs.foreground()),
            bg: color(attrs.background()),
            flags,
        }
    }

    fn color(color: ColorAttribute) -> Color {
        match color {
            ColorAttribute::Default => Color::Default,
            ColorAttribute::PaletteIndex(i) => Color::Idx(i),
            ColorAttribute::TrueColorWithPaletteFallback(c, _)
            | ColorAttribute::TrueColorWithDefaultFallback(c) => {
                let (r, g, b, _) = c.to_srgb_u8();
                Color::Rgb(r, g, b)
            }
        }
    }

    fn modes(term: &Terminal, snapshot: &mut Snapshot) {
        let mouse = if term.any_event_mouse_enabled() {
            Some(1003)
        } else if term.button_event_mouse_enabled() {
            Some(1002)
        } else if term.mouse_tracking_enabled() {
            Some(1000)
        } else {
            None
        };
        let set = [
            (term.application_cursor_keys_enabled(), 1),
            (term.application_keypad_enabled(), 66),
            (term.bracketed_paste_enabled(), 2004),
            (term.focus_tracking_enabled(), 1004),
        ];
        snapshot
            .dec_set
            .extend(set.iter().filter(|(on, _)| *on).map(|(_, code)| *code));
        snapshot.dec_set.extend(mouse);
        if term.get_mouse_encoding() == MouseEncoding::SGR {
            snapshot.dec_set.push(1006);
        }
        if term.dec_origin_mode_enabled() {
            snapshot.dec_set.push(6);
        }
        if !term.dec_auto_wrap_enabled() {
            snapshot.dec_reset.push(7);
        }
        if term.cursor_pos().visibility == CursorVisibility::Hidden {
            snapshot.dec_reset.push(25);
        }
        if term.insert_mode_enabled() {
            snapshot.ansi_set.push(4);
        }
    }
}

fn run() -> Result<String, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [name, cols, rows, path] = args.as_slice() else {
        return Err(USAGE.to_owned());
    };
    let width: u16 = cols.parse().map_err(|e| format!("cols {cols:?}: {e}"))?;
    let height: u16 = rows.parse().map_err(|e| format!("rows {rows:?}: {e}"))?;
    if width == 0 || height == 0 {
        return Err("cols and rows must be positive".to_owned());
    }
    let input = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    if name == "vt100-native" {
        return Ok(vt100_probe::native(width, height, &input));
    }
    let candidate =
        Candidate::parse(name).ok_or_else(|| format!("unknown candidate {name:?}; {USAGE}"))?;
    Ok(serialize(&capture(candidate, width, height, &input)))
}

fn main() -> ExitCode {
    match run() {
        Ok(snapshot) => match std::io::stdout().write_all(snapshot.as_bytes()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("snapshot_probe: stdout: {err}");
                ExitCode::FAILURE
            }
        },
        Err(msg) => {
            eprintln!("snapshot_probe: {msg}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Attrs, Candidate, Cell, Color, Row, Screen, Snapshot, capture, serialize};

    const WIDTH: u16 = 20;
    const HEIGHT: u16 = 5;

    fn streams() -> Vec<Vec<u8>> {
        let scrollback: String = (0..30)
            .map(|i| format!("\x1b[3{}mline {i}\x1b[0m\r\n", i % 8))
            .collect();
        vec![
            b"\x1b[31mred\x1b[0m \x1b[1;4mbold\x1b[0m\r\n\x1b[48;2;1;2;3mtrue\x1b[0m end".to_vec(),
            "wide \u{4e2d}\u{6587} Ti\u{1ebf}ng Vi\u{1ec7}t"
                .as_bytes()
                .to_vec(),
            "abcdefghijklmnopqrstuvwxyz0123456789 wraps"
                .as_bytes()
                .to_vec(),
            // A row that wraps into a row of spaces: the blank continuation must still be written.
            format!("{}{}\r\nafter", "w".repeat(20), " ".repeat(20)).into_bytes(),
            scrollback.into_bytes(),
            b"normal\r\n\x1b[?1049h\x1b[2;3H\x1b[7malt\x1b[0m\x1b[?25l".to_vec(),
            b"a\tb\tc".to_vec(),
            b"\x1b]8;;https://example.invalid/x\x1b\\link\x1b]8;;\x1b\\ plain".to_vec(),
        ]
    }

    fn assert_round_trip(candidate: Candidate) {
        for stream in streams() {
            let first = capture(candidate, WIDTH, HEIGHT, &stream);
            let second = capture(candidate, WIDTH, HEIGHT, serialize(&first).as_bytes());
            assert_eq!(
                first,
                second,
                "stream {:?}",
                String::from_utf8_lossy(&stream)
            );
        }
    }

    #[test]
    fn vt100_snapshot_should_round_trip_through_its_own_parser() {
        assert_round_trip(Candidate::Vt100);
    }

    #[test]
    fn alacritty_snapshot_should_round_trip_through_its_own_parser() {
        assert_round_trip(Candidate::Alacritty);
    }

    #[test]
    fn wezterm_snapshot_should_round_trip_through_its_own_parser() {
        assert_round_trip(Candidate::Wezterm);
    }

    #[test]
    fn hyperlinks_should_be_written_back_as_osc8() {
        let stream = b"\x1b]8;;https://example.invalid/x\x1b\\link\x1b]8;;\x1b\\ plain";
        for candidate in [Candidate::Alacritty, Candidate::Wezterm] {
            let out = serialize(&capture(candidate, WIDTH, HEIGHT, stream));
            assert!(
                out.contains("\x1b]8;;https://example.invalid/x\x1b\\link\x1b]8;;\x1b\\"),
                "{candidate:?}: {out:?}"
            );
        }
    }

    #[test]
    fn serialize_should_emit_truecolor_and_palette_sgr() {
        let cell = |text: &str, fg| Cell {
            text: text.to_owned(),
            width: 1,
            attrs: Attrs {
                fg,
                ..Attrs::default()
            },
            link: None,
        };
        let screen = Screen {
            rows: vec![Row {
                cells: vec![cell("a", Color::Rgb(1, 2, 3)), cell("b", Color::Idx(200))],
                wrapped: false,
            }],
            cursor_row: 0,
            cursor_col: 2,
            pending_wrap: false,
        };
        let snapshot = Snapshot {
            width: 2,
            height: 1,
            normal: screen,
            ..Snapshot::default()
        };

        let out = serialize(&snapshot);

        assert!(
            out.contains("38;2;1;2;3m") && out.contains("38;5;200m"),
            "{out:?}"
        );
    }
}
