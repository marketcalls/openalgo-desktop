//! What a message says of the position it is about, read from its words as the
//! trader reads them: for the sequences here and in `tests/it/scalping`.

/// Whose orders a sentence is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum By {
    Stop,
    Close,
    Both,
}

/// How much of the position they are said to send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Much {
    /// All that is held.
    All,
    /// They go on sending for it.
    Something,
    /// This much, and no more.
    Only(i64),
}

/// One thing a message says of the position, or of what is sent for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Said {
    Sends(By, Much),
    /// The position book shows the position on this side (1 long, -1 short).
    IsOn(i64),
    /// The position book shows none.
    IsNone,
    /// Nobody knows what is held.
    IsNotKnown,
}

/// How it is: a position that the position book shows, too.
#[derive(Debug, Clone, Copy)]
pub(super) struct Truth {
    /// 1 long, -1 short.
    pub(super) side: i64,
    pub(super) held: i64,
    /// What the stop would send for it now; none without a stop.
    pub(super) stop: Option<i64>,
    /// What a Close would.
    pub(super) close: i64,
}

impl Said {
    /// Whether too much is said, or too little. None when it is `true`.
    pub(super) fn says_too_much(self, truth: Truth) -> Option<bool> {
        let (by, much) = match self {
            Self::Sends(by, much) => (by, much),
            Self::IsOn(side) => return (side != truth.side).then_some(true),
            Self::IsNone | Self::IsNotKnown => return Some(false),
        };
        let compare = |sends: i64| match much {
            Much::All => (sends < truth.held).then_some(true),
            Much::Something => (sends == 0 && truth.held > 0).then_some(true),
            Much::Only(said) => (said != sends).then_some(said > sends),
        };
        let stop = truth.stop.filter(|_| by != By::Close);
        let close = Some(truth.close).filter(|_| by != By::Stop);
        let mut wrong = stop.into_iter().chain(close).filter_map(compare);
        wrong.next()
    }
}

/// What stands before the quantity that a stop or a Close still sends.
const THIS_MUCH: [(By, &str); 4] = [
    (By::Stop, "still protects the other "),
    (By::Close, "still sends the other "),
    (By::Stop, "it protects "),
    (By::Close, "a Close sends "),
];
/// The words that say that nothing is sent.
const NOTHING: [(By, &str); 9] = [
    (By::Both, "o Close and no stop"),
    (By::Both, "o second order is sent"),
    (By::Both, "othing more is sent for this position"),
    (By::Stop, "o other exit is sent"),
    (By::Stop, "o stop on this contract sends anything"),
    (By::Stop, "stop on this contract sends nothing"),
    (By::Stop, "the stop sends nothing"),
    (By::Stop, "does not send an exit until"),
    (By::Close, "a Close sends nothing"),
];
/// The words that say that all of the position is protected.
const ALL: [(By, &str); 2] = [
    (By::Stop, "still protects the position."),
    (By::Close, "still closes all that is open."),
];
/// The words that promise another exit, whatever else is under way.
const SOMETHING: [(By, &str); 3] = [
    (By::Stop, "tried again while the price is beyond the stop."),
    (By::Stop, "tries again while the price is beyond it."),
    (By::Stop, "The stop protects that part again"),
];

/// Everything the message `text` says of the position and of what is sent for
/// it; empty when it says nothing of either.
pub(super) fn said(text: &str) -> Vec<Said> {
    let this_much = THIS_MUCH.iter().filter_map(|(by, words)| {
        let (quantity, _) = number(text.split_once(words)?.1)?;
        Some(Said::Sends(*by, Much::Only(quantity)))
    });
    let others = [
        phrases(text, &NOTHING, Much::Only(0)),
        phrases(text, &ALL, Much::All),
        phrases(text, &SOMETHING, Much::Something),
    ];
    let others = others.into_iter().flatten();
    let none = text.contains("shows no open position");
    let not_known = text.contains("does not know what you hold");
    let shows = [
        shown_side(text).map(Said::IsOn),
        none.then_some(Said::IsNone),
        not_known.then_some(Said::IsNotKnown),
    ];
    let shows = shows.into_iter().flatten();
    this_much.chain(others).chain(shows).collect()
}

/// What those of `words` that are in `text` say.
fn phrases(text: &str, words: &[(By, &str)], much: Much) -> Vec<Said> {
    let those = words.iter().filter(|(_, words)| text.contains(words));
    those.map(|(by, _)| Said::Sends(*by, much)).collect()
}

/// The number `text` begins with, and what follows it.
fn number(text: &str) -> Option<(i64, &str)> {
    let end = text.find(|c: char| !c.is_ascii_digit());
    let (digits, rest) = text.split_at(end.unwrap_or(text.len()));
    digits.parse().ok().map(|n| (n, rest))
}

/// The side of the position the position book is said to show.
fn shown_side(text: &str) -> Option<i64> {
    let (_, after) = text.split_once("he position book shows ")?;
    let (_, side) = number(after)?;
    if side.starts_with(" long") {
        Some(1)
    } else if side.starts_with(" short") {
        Some(-1)
    } else {
        None
    }
}
