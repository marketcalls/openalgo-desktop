//! A program's output as whole lines, bounded per line and in all.
//!
//! Nothing of it is ever logged: a line can hold an email, a path or a key.

use tokio::io::{AsyncRead, AsyncReadExt};

const READ_AT_ONCE: usize = 64 * 1024;

/// How much of a program's output is taken.
#[derive(Debug, Clone, Copy)]
pub struct Bounds {
    /// A longer line is dropped whole.
    pub line: usize,
    /// Past this, the program is ended.
    pub all: usize,
}

/// One step of reading.
#[derive(Debug, PartialEq, Eq)]
pub enum Read {
    /// A whole line, without its end.
    Line(Vec<u8>),
    /// A line longer than a line may be; none of it is kept.
    TooLong,
    /// The program wrote more than is taken in all.
    TooMuch,
    /// The output is closed. What was written without a line end is its last
    /// line, given before this.
    Closed,
}

/// The reader. `next` loses nothing when it is dropped while it waits.
pub struct Lines<R> {
    from: R,
    bounds: Bounds,
    held: Vec<u8>,
    /// How much of `held` is known to hold no line end.
    looked: usize,
    taken: usize,
    dropping: bool,
    closed: bool,
}

impl<R: AsyncRead + Unpin> Lines<R> {
    pub fn new(from: R, bounds: Bounds) -> Self {
        Self {
            from,
            bounds,
            held: Vec::new(),
            looked: 0,
            taken: 0,
            dropping: false,
            closed: false,
        }
    }

    pub async fn next(&mut self) -> Read {
        loop {
            if let Some(read) = self.whole() {
                return read;
            }
            if self.closed {
                return self.rest();
            }
            self.held.reserve(READ_AT_ONCE);
            // Cancel safe: what was read is in `held`, or nothing was read.
            match self.from.read_buf(&mut self.held).await {
                Ok(0) | Err(_) => self.closed = true,
                Ok(n) => {
                    self.taken = self.taken.saturating_add(n);
                    if self.taken > self.bounds.all {
                        self.held = Vec::new();
                        self.looked = 0;
                        self.closed = true;
                        return Read::TooMuch;
                    }
                }
            }
        }
    }

    /// The next line already read, if there is one.
    fn whole(&mut self) -> Option<Read> {
        let end = self.held[self.looked..].iter().position(|b| *b == b'\n');
        let Some(end) = end.map(|at| at + self.looked) else {
            self.looked = self.held.len();
            if self.looked > self.bounds.line {
                self.held.clear();
                self.looked = 0;
                self.dropping = true;
            }
            return None;
        };
        let after = self.held.split_off(end + 1);
        let mut line = std::mem::replace(&mut self.held, after);
        self.looked = 0;
        line.pop();
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        if std::mem::take(&mut self.dropping) || line.len() > self.bounds.line {
            return Some(Read::TooLong);
        }
        Some(Read::Line(line))
    }

    fn rest(&mut self) -> Read {
        let line = std::mem::take(&mut self.held);
        self.looked = 0;
        if std::mem::take(&mut self.dropping) {
            return Read::TooLong;
        }
        if line.is_empty() {
            return Read::Closed;
        }
        Read::Line(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: Bounds = Bounds { line: 8, all: 40 };

    async fn all(text: &[u8], bounds: Bounds) -> Vec<Read> {
        let mut lines = Lines::new(text, bounds);
        let mut read = Vec::new();
        loop {
            let next = lines.next().await;
            let over = matches!(next, Read::Closed | Read::TooMuch);
            read.push(next);
            if over {
                return read;
            }
        }
    }

    fn line(text: &str) -> Read {
        Read::Line(text.as_bytes().to_vec())
    }

    #[tokio::test]
    async fn whole_lines_and_what_has_no_end() {
        assert_eq!(
            all(b"one\ntwo\r\n\nlast", SMALL).await,
            [
                line("one"),
                line("two"),
                line(""),
                line("last"),
                Read::Closed
            ]
        );
    }

    #[tokio::test]
    async fn a_line_too_long_is_dropped_whole_and_the_next_is_read() {
        assert_eq!(
            all(b"12345678\n123456789\nnext\n", SMALL).await,
            [line("12345678"), Read::TooLong, line("next"), Read::Closed]
        );
        // Also one that never ends.
        assert_eq!(
            all(b"1234567890", SMALL).await,
            [Read::TooLong, Read::Closed]
        );
    }

    /// Read a few bytes at a time, as a pipe gives them: the same lines, and
    /// never more held than a line may be and one read.
    #[tokio::test]
    async fn the_pieces_a_pipe_gives_make_the_same_lines() {
        let bounds = Bounds {
            line: 8,
            all: 1 << 20,
        };
        let (mut to, from) = tokio::io::duplex(3);
        let writing = tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            to.write_all(&[b'x'; 5000]).await.unwrap();
            to.write_all(b"\nshort\n").await.unwrap();
        });
        let mut lines = Lines::new(from, bounds);
        assert_eq!(lines.next().await, Read::TooLong);
        assert_eq!(lines.next().await, line("short"));
        assert!(lines.held.len() <= bounds.line + 3, "{}", lines.held.len());
        assert_eq!(lines.next().await, Read::Closed);
        writing.await.unwrap();
    }

    #[tokio::test]
    async fn a_flood_ends_the_reading() {
        let text = b"1234567\n".repeat(6);
        let read = all(&text, SMALL).await;
        assert_eq!(read.last(), Some(&Read::TooMuch));
        let mut lines = Lines::new(&text[..], SMALL);
        while lines.next().await != Read::TooMuch {}
        assert_eq!(lines.next().await, Read::Closed);
    }
}
