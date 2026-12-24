//! For tests that read this crate's own log.

use std::sync::OnceLock;

/// Two quiet TRACE dispatchers that live as long as the test binary. Call it
/// before installing a subscriber that captures the log.
///
/// tracing-core caches, per log statement, whether any subscriber can see
/// it. While at most one dispatcher is registered it asks only the calling
/// thread's subscriber, so a statement first run on a test thread with none
/// is cached as never seen, and a capture on another thread then misses it:
/// a test that a secret stays out of the log would pass without having seen
/// the line. With two dispatchers always registered every cache entry asks
/// all of them, these two answer "seen", and the line reaches whichever
/// subscriber the logging thread has.
pub(crate) fn keep_every_log_line_reachable() {
    static KEPT: OnceLock<[tracing::Dispatch; 2]> = OnceLock::new();
    KEPT.get_or_init(|| {
        let quiet = || {
            tracing::Dispatch::new(
                tracing_subscriber::fmt()
                    .with_max_level(tracing::Level::TRACE)
                    .with_writer(std::io::sink)
                    .finish(),
            )
        };
        [quiet(), quiet()]
    });
}
