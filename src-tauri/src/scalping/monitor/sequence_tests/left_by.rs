//! What a message says of the position it is about, read from its words as the
//! trader reads them: for the sequences here and in `tests/it/scalping`.

/// One thing a message says of what the stop, or a Close, sends for the
/// position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Said {
    /// All that is held.
    All,
    /// It goes on sending for it.
    Something,
    /// This much, and no more.
    Only(i64),
}

impl Said {
    /// Beside a stop that would send `sends` of the `held`: whether too much is
    /// said, or too little. None when it is true.
    pub(super) fn says_too_much(self, sends: i64, held: i64) -> Option<bool> {
        match self {
            Self::All => (sends < held).then_some(true),
            Self::Something => (sends == 0 && held > 0).then_some(true),
            Self::Only(said) => (said != sends).then_some(said > sends),
        }
    }
}

/// What stands before the quantity that a stop or a Close still sends.
const THIS_MUCH: [&str; 4] = [
    "still protects the other ",
    "still sends the other ",
    "it protects ",
    "a Close sends ",
];
/// The words that say that nothing is sent.
const NOTHING: [&str; 7] = [
    "o Close and no stop",
    "o second order is sent",
    "o other exit is sent",
    "o stop on this contract sends anything",
    "othing more is sent for this position",
    "sends nothing until",
    "does not send an exit until",
];
/// The words that say that all of the position is protected.
const ALL: [&str; 2] = [
    "still protects the position.",
    "still closes all that is open.",
];
/// The words that promise another exit, whatever else is under way.
const SOMETHING: [&str; 3] = [
    "tried again while the price is beyond the stop.",
    "tries again while the price is beyond it.",
    "The stop protects that part again",
];

/// Everything the message `text` says of what is sent for the position; empty
/// when it says nothing of it.
pub(super) fn said(text: &str) -> Vec<Said> {
    let number = |after: &str| -> Option<i64> {
        let end = after.find(|c: char| !c.is_ascii_digit());
        after[..end.unwrap_or(after.len())].parse().ok()
    };
    let this_much = THIS_MUCH.iter().filter_map(|words| {
        let (_, after) = text.split_once(words)?;
        number(after).map(Said::Only)
    });
    let is_said = |words: &[&str]| words.iter().any(|words| text.contains(words));
    let others = [
        (Said::Only(0), is_said(&NOTHING)),
        (Said::All, is_said(&ALL)),
        (Said::Something, is_said(&SOMETHING)),
    ];
    let others = others.into_iter().filter(|(_, is)| *is);
    this_much.chain(others.map(|(said, _)| said)).collect()
}
