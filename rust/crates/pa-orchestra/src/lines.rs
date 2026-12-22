//! Bounded reading of a process's output.

use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};

/// A buffer a long line grew is given back after the line.
const KEPT_BUFFER: usize = 64 * 1024;

/// Calls `on_line` for each line that is not empty, until the output ends. A line longer than `max`
/// bytes is dropped, and no more than `max` bytes of it are ever held.
pub async fn read_lines(out: impl AsyncRead + Unpin, max: usize, mut on_line: impl FnMut(&[u8])) {
    let mut out = BufReader::new(out);
    let mut line = Vec::new();
    let mut too_long = false;
    while let Ok(chunk) = out.fill_buf().await {
        if chunk.is_empty() {
            break;
        }
        let end = chunk.iter().position(|byte| *byte == b'\n');
        let part = &chunk[..end.unwrap_or(chunk.len())];
        let used = part.len() + usize::from(end.is_some());
        too_long = too_long || line.len() + part.len() > max;
        if too_long {
            line = Vec::new();
        } else {
            line.extend_from_slice(part);
        }
        out.consume(used);
        if end.is_some() {
            deliver(&line, &mut on_line);
            too_long = false;
            line.clear();
            line.shrink_to(KEPT_BUFFER);
        }
    }
    deliver(&line, &mut on_line);
}

fn deliver(line: &[u8], on_line: &mut impl FnMut(&[u8])) {
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    if !line.is_empty() {
        on_line(line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn lines(input: &[u8], max: usize) -> Vec<String> {
        let mut lines = Vec::new();
        read_lines(input, max, |line| {
            lines.push(String::from_utf8_lossy(line).into_owned());
        })
        .await;
        lines
    }

    #[tokio::test]
    async fn lines_come_whole_and_empty_ones_do_not() {
        assert_eq!(lines(b"a\n\nb c\r\nlast", 10).await, ["a", "b c", "last"]);
    }

    #[tokio::test]
    async fn a_line_over_the_limit_is_dropped_and_the_next_one_is_read() {
        let mut input = vec![b'x'; 50_000];
        input.extend(b"\nok\n");
        assert_eq!(lines(&input, 100).await, ["ok"]);
        assert_eq!(lines(&vec![b'x'; 50_000], 100).await, Vec::<String>::new());
        assert_eq!(lines(b"12345\n123456\n", 5).await, ["12345"]);
    }
}
