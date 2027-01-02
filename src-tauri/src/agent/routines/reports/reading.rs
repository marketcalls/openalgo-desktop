//! What a run's answer asks for by its last line (the web's `reports.read`).

use regex::Regex;
use std::sync::LazyLock;

/// What the last line is when there is nothing to tell.
const QUIET_LINE: &str = "NOTHING NEW";
/// What the last line starts with when the trader is asked.
const ASKS_LINE: &str = "NEEDS INPUT";

/// How a run is told to report, at the end of what it is asked (the web's
/// `RULES`).
pub const RULES: &str = concat!(
    "How this run reports: your final answer is written into the trader's chat with this ",
    "bot as this routine's report, and sent to the channels the routine chose. When the run ",
    "found nothing worth the trader's attention, make the last line of your answer exactly ",
    "NOTHING NEW: nothing is then written or sent. When you need the trader to decide ",
    "something before you go on, make the last line NEEDS INPUT: followed by one question; ",
    "the trader answers it in that chat."
);

/// What a report says when a table of its run found no room in it.
const NOT_ALL: &str = "Not every table of this run fitted here: they are all in its own chat.";

/// What a model dresses a line with.
const DRESS: &str = r"[\s*_`~>#]*";

static QUIET: LazyLock<Option<Regex>> = LazyLock::new(|| {
    let line = format!(r"(?i)^{}{}[\s*_`~.!]*$", DRESS, QUIET_LINE);
    Regex::new(&line).ok()
});

static ASKS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    let line = format!(
        r"(?i)^{d}{}{d}:{d}(?P<question>.+?)[\s*_`~]*$",
        ASKS_LINE,
        d = DRESS
    );
    Regex::new(&line).ok()
});

/// What a run's answer says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reading {
    /// Nothing at all.
    Empty,
    /// It looked, and there is nothing to tell.
    Quiet,
    Report {
        /// As the trader reads it, its question included.
        text: String,
        question: Option<String>,
    },
}

impl Reading {
    /// The same with the tables of what the run drew: after what it said and
    /// before what it asks. A run that says there is nothing new keeps them in
    /// its own chat, and one that said nothing else reports them.
    ///
    /// The report stays within `most` characters, and a table that does not
    /// fit is left out whole: cut in a row, it would show half a figure.
    pub fn with_tables(self, tables: &[String], most: usize) -> Reading {
        if tables.is_empty() {
            return self;
        }
        let (text, question) = match self {
            Reading::Quiet => return Reading::Quiet,
            Reading::Empty => (String::new(), None),
            Reading::Report { text, question } => (text, question),
        };
        let asks = question.as_ref().map(|q| format!("Question: {}", q));
        let said = asks.as_ref().and_then(|asks| text.strip_suffix(asks));
        let said = said.unwrap_or(&text).trim_end();
        let long = |part: &str| part.chars().count() + 2;
        let mut parts: Vec<&str> = [said].into_iter().filter(|s| !s.is_empty()).collect();
        let mut room =
            most.saturating_sub(long(said) + asks.as_deref().map_or(0, long) + long(NOT_ALL));
        let mut left_out = false;
        for table in tables {
            match room.checked_sub(long(table)) {
                Some(left) => {
                    room = left;
                    parts.push(table);
                }
                None => left_out = true,
            }
        }
        parts.extend(left_out.then_some(NOT_ALL));
        parts.extend(asks.as_deref());
        Reading::Report {
            text: parts.join("\n\n"),
            question,
        }
    }
}

impl Reading {
    /// The same after `first`, which the trader is told in any case; as it is
    /// where that is empty.
    pub fn after(self, first: &str) -> Reading {
        if first.is_empty() {
            return self;
        }
        match self {
            Reading::Empty | Reading::Quiet => Reading::Report {
                text: first.to_string(),
                question: None,
            },
            Reading::Report { text, question } => Reading::Report {
                text: format!("{}\n\n{}", first, text),
                question,
            },
        }
    }
}

/// At most `most` characters of a report, in whole lines where it has more
/// than one: half a row of a table would show half a figure.
pub fn shortened(text: &str, most: usize) -> &str {
    let Some((end, _)) = text.char_indices().nth(most) else {
        return text;
    };
    let head = &text[..end];
    head.rfind('\n').map_or(head, |line| &head[..line])
}

/// Read a run's answer by its last line.
pub fn read(answer: &str) -> Reading {
    let answer = answer.trim_end();
    let (before, last) = match answer.rsplit_once('\n') {
        Some((before, last)) => (before.trim(), last),
        None => ("", answer),
    };
    if last.trim().is_empty() {
        return Reading::Empty;
    }
    if QUIET.as_ref().is_some_and(|quiet| quiet.is_match(last)) {
        return Reading::Quiet;
    }
    let asked = ASKS.as_ref().and_then(|asks| asks.captures(last));
    let Some(question) = asked.and_then(|found| found.name("question")) else {
        return Reading::Report {
            text: answer.trim().to_string(),
            question: None,
        };
    };
    let question = question.as_str().trim().to_string();
    let text = match before {
        "" => format!("Question: {}", question),
        said => format!("{}\n\nQuestion: {}", said, question),
    };
    Reading::Report {
        text,
        question: Some(question),
    }
}

/// What a run that broke off reports: what it had said, and that it did not
/// finish.
pub fn read_broken(answer: &str, why: &str) -> Reading {
    let ended = format!("The run ended with an error: {}", why);
    let text = match answer.trim() {
        "" => ended,
        said => format!("{}\n\n{}", said, ended),
    };
    Reading::Report {
        text,
        question: None,
    }
}
