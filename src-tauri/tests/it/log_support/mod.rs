//! Log lines captured by a test, whatever the tests beside it log.

use tracing::Dispatch;
use tracing_subscriber::fmt::MakeWriter;

/// Keeps a capture installed on the thread that made it.
pub struct Capturing {
    _guard: tracing::subscriber::DefaultGuard,
    /// While only one subscriber is registered in the process, tracing
    /// decides whether a log line is wanted from the subscriber of the
    /// thread that reaches it first, and keeps that answer: a line another
    /// test's thread logged first (with no subscriber, so "never") is then
    /// never captured. With a second one registered it asks on every line.
    _second: Dispatch,
}

/// Write every line of `level` and above logged on this thread to `writer`,
/// while the returned guard lives (tests run on the current-thread runtime,
/// so the tasks they spawn log here too).
pub fn capture<W>(level: tracing::Level, writer: W) -> Capturing
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    let second = Dispatch::new(tracing::subscriber::NoSubscriber::default());
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(level)
        .with_ansi(false)
        .with_writer(writer)
        .finish();
    Capturing {
        _guard: tracing::subscriber::set_default(subscriber),
        _second: second,
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Lines(Arc<Mutex<Vec<u8>>>);

    impl Write for Lines {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// `no_access_token_reaches_a_log` waited for a line that another test's
    /// thread had logged first, and never got it.
    #[test]
    fn a_line_another_thread_logged_first_is_captured() {
        fn line() {
            tracing::warn!("logged on two threads");
        }
        let lines = Lines::default();
        let writer = lines.clone();
        let _capturing = super::capture(tracing::Level::TRACE, move || writer.clone());
        std::thread::spawn(line).join().unwrap();
        line();
        let text = String::from_utf8(lines.0.lock().unwrap().clone()).unwrap();
        assert_eq!(text.matches("logged on two threads").count(), 1, "{}", text);
    }
}
