//! `company-pty-host`: the PTY helper the board server talks to over stdio.
//!
//! The Rust build of `dist/company-pty-host.js` (`server/src/company/ptyHost.ts`),
//! speaking the same newline-delimited JSON: requests on stdin, replies and
//! `data`/`exit` events on stdout. The server starts it when
//! `PIXEL_AGENTS_PTY_HOST` names this executable. Requests are handled in
//! order; stdin closing (the server is gone) kills every PTY and exits.

use std::io::{BufRead, BufReader};
use std::process::ExitCode;

use pa_os::pty::{Control, PtyHost};

fn main() -> ExitCode {
    let host = PtyHost::new(Box::new(std::io::stdout()));
    let mut input = BufReader::new(std::io::stdin().lock());
    let mut line = Vec::new();
    loop {
        line.clear();
        match input.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let text = String::from_utf8_lossy(&line);
        if host.handle_line(text.trim_end_matches(['\n', '\r'])) == Control::Exit {
            return ExitCode::SUCCESS;
        }
    }
    host.dispose();
    ExitCode::SUCCESS
}
