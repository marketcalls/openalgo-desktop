//! What tells the processes of one started program from every other: a random
//! word in its environment, which everything it starts inherits, and in the
//! name of its private folder, so that what a crash left running can be
//! found at the next start.

/// The environment variable. It is no secret and no setting: nothing reads
/// it but the guard and the search for what was left running.
pub const ENV: &str = "OPENALGO_ENGINE_MARK";

const BYTES: usize = 16;

/// One program's mark: 32 hex digits.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Mark(String);

impl Mark {
    pub fn random() -> Self {
        Self(hex::encode(rand::random::<[u8; BYTES]>()))
    }

    /// A mark as it was written, or `None` for anything else.
    pub fn read(text: &str) -> Option<Self> {
        let hex = text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        (hex && text.len() == 2 * BYTES).then(|| Self(text.to_string()))
    }

    /// The mark this process carries itself (the guard).
    #[cfg(unix)]
    pub fn carried() -> Option<Self> {
        Self::read(std::env::var(ENV).ok()?.as_str())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_reads_back_and_nothing_else_does() {
        let mark = Mark::random();
        assert_eq!(Mark::read(mark.as_str()), Some(mark.clone()));
        assert_ne!(Mark::random(), mark);
        for bad in ["", "..", "g".repeat(32).as_str(), &mark.as_str()[1..]] {
            assert_eq!(Mark::read(bad), None, "{bad}");
        }
    }
}
