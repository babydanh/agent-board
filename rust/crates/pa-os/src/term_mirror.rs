//! Headless mirror of one PTY, and the snapshot a late-attaching client replays.
//!
//! The Node helper (`server/src/company/ptyHost.ts`) mirrors each PTY into
//! `@xterm/headless` and hands out `@xterm/addon-serialize` output. This is the
//! Rust counterpart chosen by the terminal spike (task 2.1, design §7):
//! `alacritty_terminal` stores the screen and the serializer below writes it as
//! escape sequences that rebuild the same screen in a fresh xterm.js of the same
//! size: the normal buffer with its scrollback, then the alternate screen if it
//! is up, then modes, cursor and pen.
//!
//! Like the Node snapshot, it does not carry the scroll region, character sets,
//! tab stops or the DECSC saved cursor; alacritty has no blink attribute.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::sync::Arc;

use alacritty_terminal::event::VoidListener;
use alacritty_terminal::grid::{Dimensions, Grid};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell as AlCell, Flags, Hyperlink};
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color as AlColor, Processor};

/// Scrollback kept by the mirror; the same as the Node mirror in `ptyHost.ts`.
pub const SCROLLBACK: usize = 5000;

/// Longest OSC 8 URI the snapshot writes back; a longer link is dropped.
const MAX_LINK_BYTES: usize = 2048;

const BOLD: u16 = 1;
const DIM: u16 = 1 << 1;
const ITALIC: u16 = 1 << 2;
const UNDERLINE: u16 = 1 << 3;
const INVERSE: u16 = 1 << 4;
const INVISIBLE: u16 = 1 << 5;
const STRIKE: u16 = 1 << 6;
/// Attribute flag to its SGR "on" parameter.
const FLAG_SGR: [(u16, u8); 7] = [
    (BOLD, 1),
    (DIM, 2),
    (ITALIC, 3),
    (UNDERLINE, 4),
    (INVERSE, 7),
    (INVISIBLE, 8),
    (STRIKE, 9),
];

/// One PTY's screen, fed with the same bytes the clients receive.
pub struct TermMirror {
    term: Term<VoidListener>,
    parser: Processor,
}

impl TermMirror {
    /// A blank mirror of `cols` x `rows` (each at least 1).
    #[must_use]
    pub fn new(cols: u16, rows: u16) -> Self {
        let config = Config {
            scrolling_history: SCROLLBACK,
            ..Config::default()
        };
        Self {
            term: Term::new(config, &Size::new(cols, rows), VoidListener),
            parser: Processor::new(),
        }
    }

    /// Parses PTY output into the mirror.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
    }

    /// Resizes the mirror (and reflows it) like `Terminal.resize` in xterm.js.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        self.term.resize(Size::new(cols, rows));
    }

    /// The escape sequences that rebuild this screen in a fresh terminal of the
    /// same size. Takes `&mut self` only to read the hidden normal buffer while
    /// the alternate screen is up; the live state is left as it was.
    pub fn snapshot(&mut self) -> String {
        serialize(&self.capture())
    }

    fn capture(&mut self) -> Snapshot {
        let mode = *self.term.mode();
        let mut snapshot = Snapshot {
            width: self.term.columns(),
            height: self.term.screen_lines(),
            pen: attrs(&self.term.grid().cursor.template),
            ..Snapshot::default()
        };
        modes(mode, &mut snapshot);
        if mode.contains(TermMode::ALT_SCREEN) {
            snapshot.alt = Some(screen(self.term.grid()));
            snapshot.normal = self.hidden_normal_screen();
        } else {
            snapshot.normal = screen(self.term.grid());
        }
        snapshot
    }

    /// Reads the normal buffer while the alternate screen is up, without
    /// changing the live state. alacritty keeps that grid private and
    /// `swap_alt` is its only public way in. Swapping back runs alacritty's
    /// "enter the alternate screen" path, which resets the alternate grid and
    /// copies the normal cursor into it, so the alternate grid is restored from
    /// a clone afterwards. The one other write on that path,
    /// `normal.saved_cursor = normal.cursor`, is what alacritty already did when
    /// the alternate screen was entered, and the normal cursor cannot move
    /// while the alternate screen is up.
    fn hidden_normal_screen(&mut self) -> Screen {
        let alt = self.term.grid().clone();
        self.term.swap_alt();
        let normal = screen(self.term.grid());
        self.term.swap_alt();
        *self.term.grid_mut() = alt;
        normal
    }
}

/// Terminal size in cells, as alacritty wants it.
struct Size {
    cols: usize,
    lines: usize,
}

impl Size {
    fn new(cols: u16, rows: u16) -> Self {
        Self {
            cols: usize::from(cols.max(1)),
            lines: usize::from(rows.max(1)),
        }
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.lines
    }

    fn screen_lines(&self) -> usize {
        self.lines
    }

    fn columns(&self) -> usize {
        self.cols
    }
}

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
    link: Option<Arc<str>>,
}

impl Cell {
    fn is_blank(&self) -> bool {
        self.text.is_empty()
            && self.width == 1
            && self.attrs == Attrs::default()
            && self.link.is_none()
    }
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
    width: usize,
    height: usize,
    normal: Screen,
    alt: Option<Screen>,
    pen: Attrs,
    dec_set: Vec<u16>,
    dec_reset: Vec<u16>,
    ansi_set: Vec<u16>,
}

/// alacritty stores a typed space and a never-written cell differently (and
/// keeps a literal tab in the cell a tab started from); xterm.js renders them
/// all the same, so the model folds them into one blank.
fn cell_text(text: &str) -> String {
    if text == " " || text == "\t" {
        String::new()
    } else {
        text.to_owned()
    }
}

/// A URI is written back inside an escape sequence, so one carrying control
/// characters (which could end that sequence early) is dropped, and so is one
/// over `MAX_LINK_BYTES`.
fn is_safe_link(uri: &str) -> bool {
    uri.len() <= MAX_LINK_BYTES && !uri.chars().any(char::is_control)
}

/// The snapshot link of each alacritty hyperlink, one `Arc<str>` per distinct
/// URI, so a link repeated across the scrollback is not copied once per cell.
#[derive(Default)]
struct Links {
    /// The last hyperlink seen and its answer: the cells of one OSC 8 link
    /// share alacritty's allocation, so a run is matched by address. The
    /// hyperlink is kept alive so that address cannot be reused meanwhile.
    last: Option<(Hyperlink, Option<Arc<str>>)>,
    uris: HashSet<Arc<str>>,
}

impl Links {
    fn get(&mut self, link: Hyperlink) -> Option<Arc<str>> {
        let same_run = |(seen, _): &&(Hyperlink, _)| std::ptr::eq(seen.uri(), link.uri());
        if let Some((_, uri)) = self.last.as_ref().filter(same_run) {
            return uri.clone();
        }
        let uri = is_safe_link(link.uri()).then(|| self.intern(link.uri()));
        self.last = Some((link, uri.clone()));
        uri
    }

    fn intern(&mut self, uri: &str) -> Arc<str> {
        if let Some(known) = self.uris.get(uri) {
            return Arc::clone(known);
        }
        let uri: Arc<str> = Arc::from(uri);
        self.uris.insert(Arc::clone(&uri));
        uri
    }
}

fn screen(grid: &Grid<AlCell>) -> Screen {
    let history = i32::try_from(grid.history_size()).unwrap_or(i32::MAX);
    let lines = i32::try_from(grid.screen_lines()).unwrap_or(i32::MAX);
    let columns = grid.columns();
    let mut hyperlinks = Links::default();
    let rows = (-history..lines)
        .map(|line| {
            let row = &grid[Line(line)];
            let cells: Vec<Cell> = (0..columns)
                .map(|c| cell(&row[Column(c)], &mut hyperlinks))
                .collect();
            let wrapped = columns > 0 && row[Column(columns - 1)].flags.contains(Flags::WRAPLINE);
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

fn cell(cell: &AlCell, links: &mut Links) -> Cell {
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
    Cell {
        text: cell_text(&text),
        width,
        attrs: attrs(cell),
        link: cell.hyperlink().and_then(|h| links.get(h)),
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
        1003
    } else if mode.contains(TermMode::MOUSE_DRAG) {
        1002
    } else {
        1000
    };
    let set = [
        (TermMode::APP_CURSOR, 1),
        (TermMode::APP_KEYPAD, 66),
        (TermMode::BRACKETED_PASTE, 2004),
        (TermMode::FOCUS_IN_OUT, 1004),
        (TermMode::MOUSE_MODE, mouse),
        (TermMode::SGR_MOUSE, 1006),
        (TermMode::ORIGIN, 6),
    ];
    snapshot.dec_set.extend(
        set.iter()
            .filter(|(m, _)| mode.intersects(*m))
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

/// Writes a snapshot as escape sequences for a fresh terminal of the same size,
/// the way `@xterm/addon-serialize` does.
fn serialize(snapshot: &Snapshot) -> String {
    let mut writer = Writer {
        out: String::new(),
        pen: Attrs::default(),
        link: None,
        width: snapshot.width,
        height: snapshot.height,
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
    link: Option<Arc<str>>,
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
        self.set_link(cell.link.as_ref());
        self.set_pen(cell.attrs);
        self.out.push_str(if cell.text.is_empty() {
            " "
        } else {
            &cell.text
        });
    }

    fn set_link(&mut self, link: Option<&Arc<str>>) {
        if self.link.as_ref() == link {
            return;
        }
        let _ = write!(self.out, "\x1b]8;;{}\x1b\\", link.map_or("", |uri| &**uri));
        self.link = link.cloned();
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

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::TermMirror;

    const WIDTH: u16 = 20;
    const HEIGHT: u16 = 5;

    fn mirror(input: &[u8]) -> TermMirror {
        let mut mirror = TermMirror::new(WIDTH, HEIGHT);
        mirror.feed(input);
        mirror
    }

    fn streams() -> Vec<Vec<u8>> {
        let scrollback = (0..30).fold(String::new(), |mut acc, i| {
            let _ = write!(acc, "\x1b[3{}mline {i}\x1b[0m\r\n", i % 8);
            acc
        });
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

    #[test]
    fn snapshot_should_rebuild_the_same_screen_in_a_fresh_mirror() {
        for stream in streams() {
            let mut live = mirror(&stream);
            let replayed = mirror(live.snapshot().as_bytes()).capture();

            assert_eq!(
                live.capture(),
                replayed,
                "stream {:?}",
                String::from_utf8_lossy(&stream)
            );
        }
    }

    #[test]
    fn snapshot_should_write_hyperlinks_back_as_osc8() {
        let stream = b"\x1b]8;;https://example.invalid/x\x1b\\link\x1b]8;;\x1b\\ plain";

        let out = mirror(stream).snapshot();

        assert!(
            out.contains("\x1b]8;;https://example.invalid/x\x1b\\link\x1b]8;;\x1b\\"),
            "{out:?}"
        );
    }

    fn linked(uri: &str) -> Vec<u8> {
        format!("\x1b]8;;{uri}\x1b\\link\x1b]8;;\x1b\\").into_bytes()
    }

    #[test]
    fn snapshot_should_drop_a_link_whose_uri_is_over_2_kib() {
        let uri = format!("https://example.invalid/{}", "a".repeat(2048));

        let out = mirror(&linked(&uri)).snapshot();

        assert!(
            !out.contains("\x1b]8;;h"),
            "snapshot of {} bytes",
            out.len()
        );
    }

    #[test]
    fn snapshot_should_keep_a_link_whose_uri_is_exactly_2_kib() {
        let prefix = "https://example.invalid/";
        let uri = format!("{prefix}{}", "a".repeat(2048 - prefix.len()));

        let out = mirror(&linked(&uri)).snapshot();

        assert!(out.contains(&format!("\x1b]8;;{uri}\x1b\\link")));
    }

    #[test]
    fn cells_of_one_link_should_share_one_uri_allocation() {
        let mut live = mirror(&linked("https://example.invalid/x"));

        let row = &live.capture().normal.rows[0];

        match (&row.cells[0].link, &row.cells[3].link) {
            (Some(first), Some(last)) => assert!(std::ptr::eq(first.as_ptr(), last.as_ptr())),
            other => panic!("cells carry no link: {other:?}"),
        }
    }

    #[test]
    fn a_link_sent_again_should_share_the_first_uri_allocation() {
        let uri = "https://example.invalid/x";
        let mut stream = linked(uri);
        stream.extend_from_slice(b" ");
        stream.extend(linked(uri));
        let mut live = mirror(&stream);

        let row = &live.capture().normal.rows[0];

        match (&row.cells[0].link, &row.cells[5].link) {
            (Some(first), Some(again)) => assert!(std::ptr::eq(first.as_ptr(), again.as_ptr())),
            other => panic!("cells carry no link: {other:?}"),
        }
    }

    #[test]
    fn snapshot_should_include_the_hidden_normal_buffer_while_the_alt_screen_is_up() {
        let out = mirror(b"shell prompt\r\n\x1b[?1049h\x1b[Htui").snapshot();

        let alt_at = out.find("\x1b[?1049h").unwrap_or(usize::MAX);
        let normal_at = out.find("shell prompt").unwrap_or(usize::MAX);
        assert!(normal_at < alt_at && alt_at < usize::MAX, "{out:?}");
    }

    #[test]
    fn snapshot_should_not_change_the_live_state_while_the_alt_screen_is_up() {
        // DECSC inside the alternate screen, restored after the snapshot.
        let before =
            b"history 1\r\nhistory 2\r\n$ \x1b[?1049h\x1b[2;3H\x1b[44mtui\x1b7\x1b[5;1Hstatus";
        let after = b"\x1b8 more\x1b[?1049l typed after the tui";
        let mut probed = mirror(before);
        let mut untouched = mirror(before);

        let _ = probed.snapshot();
        probed.feed(after);
        untouched.feed(after);

        assert_eq!(probed.capture(), untouched.capture());
    }

    #[test]
    fn resize_should_change_the_snapshot_size() {
        let mut live = mirror(b"abc");

        live.resize(30, 8);

        assert_eq!((live.capture().width, live.capture().height), (30, 8));
    }
}
