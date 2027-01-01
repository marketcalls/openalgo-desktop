//! The notice on a model that runs in a circle (the web's repeat notice,
//! `services/agent/turn_watch.py`, openalgo#2762): the same tool with the
//! same arguments again and again. It only tells; the limit on tool calls
//! and Stop are what end such an answer.
//!
//! The web quotes the call itself, `get_quote(symbol="INFY")`. Here it is
//! said as the live line says it, which a trader can read.

use super::status::names_or_reads_as_code;
use serde_json::{Map, Value};
use std::collections::HashMap;

/// The identical calls at which the trader is told (the web's
/// `REPEAT_NOTICE_AT`).
const TOLD_AT: [usize; 3] = [5, 10, 20];

/// How often each call ran for one question. It holds as many calls as a
/// question may make (`super::TOOL_CALL_LIMIT`).
#[derive(Debug, Default)]
pub struct Repeats(HashMap<String, usize>);

impl Repeats {
    /// Count one call that does `phrase`; what to tell the trader, when this
    /// one is the fifth, tenth or twentieth of its kind.
    pub fn saw(&mut self, name: &str, args: &Map<String, Value>, phrase: &str) -> Option<String> {
        let call = format!("{}\n{}", name, Value::Object(args.clone()));
        let times = self.0.entry(call).or_default();
        *times += 1;
        TOLD_AT.contains(times).then(|| {
            let step = if names_or_reads_as_code(phrase) {
                String::new()
            } else {
                format!(": {}", phrase)
            };
            format!(
                "The same step has run {} times in this answer{}. It may be stuck; Stop ends it.",
                times, step
            )
        })
    }

    /// The trader sent something new, so the count begins again.
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn told(seen: &mut Repeats, times: usize, args: Value) -> Vec<String> {
        let args = args.as_object().unwrap();
        (0..times)
            .filter_map(|_| seen.saw("get_quote", args, "Checking the SBIN price"))
            .collect()
    }

    /// The web's `test_the_fifth_tenth_and_twentieth_identical_call_are_named`.
    #[test]
    fn the_fifth_tenth_and_twentieth_identical_call_are_told() {
        let said = told(
            &mut Repeats::default(),
            20,
            json!({"symbol": "SBIN", "exchange": "NSE"}),
        );
        assert_eq!(
            said,
            [5, 10, 20].map(|n| format!(
                "The same step has run {} times in this answer: Checking the SBIN price. It may be stuck; Stop ends it.",
                n
            ))
        );
    }

    #[test]
    fn other_arguments_are_another_call_and_their_order_is_not() {
        let mut seen = Repeats::default();
        assert!(told(&mut seen, 4, json!({"symbol": "SBIN", "exchange": "NSE"})).is_empty());
        assert!(told(&mut seen, 4, json!({"symbol": "TCS", "exchange": "NSE"})).is_empty());
        assert_eq!(
            told(&mut seen, 1, json!({"exchange": "NSE", "symbol": "SBIN"})).len(),
            1
        );
    }

    #[test]
    fn a_message_sent_into_the_answer_starts_the_count_again() {
        let mut seen = Repeats::default();
        told(&mut seen, 4, json!({}));
        seen.clear();
        assert!(told(&mut seen, 4, json!({})).is_empty());
        assert_eq!(told(&mut seen, 1, json!({})).len(), 1);
    }

    /// The web quotes the call and masks what it can; nothing is quoted here.
    #[test]
    fn words_that_read_as_code_are_left_out() {
        let mut seen = Repeats::default();
        let last = (0..5)
            .filter_map(|_| seen.saw("web_search", &Map::new(), "Searching for get_quotes(x)"))
            .next_back();
        assert_eq!(
            last.unwrap(),
            "The same step has run 5 times in this answer. It may be stuck; Stop ends it."
        );
    }
}
