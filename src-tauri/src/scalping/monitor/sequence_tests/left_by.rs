//! What a message says is still sent for a position, read from its words as
//! the trader reads them: for the sequences here and in `tests/it/scalping`.

/// What stands before the quantity that a stop or a Close still sends.
const SOMETHING: [&str; 4] = [
    "still protects the other ",
    "still sends the other ",
    "it protects ",
    "a Close sends ",
];
/// The words that say that nothing is sent.
const NOTHING: [&str; 3] = [
    "o Close and no stop",
    "o second order is sent",
    "othing more is sent for this position",
];

/// How much is still sent by the message `text`; none when it does not say.
pub(super) fn left_by(text: &str) -> Option<i64> {
    let after = |words: &&str| text.split_once(*words).map(|(_, after)| after);
    let number = |after: &str| -> Option<i64> {
        let end = after.find(|c: char| !c.is_ascii_digit());
        after[..end.unwrap_or(after.len())].parse().ok()
    };
    let something = SOMETHING.iter().filter_map(after).find_map(number);
    let nothing = || NOTHING.iter().any(|words| text.contains(words));
    something.or_else(|| nothing().then_some(0))
}
