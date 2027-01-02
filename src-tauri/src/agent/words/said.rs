//! What the trader said in a message of theirs: the words the web tools, a
//! connector's call and a chart's caption may take from it.
//!
//! The answer to a question card is written `Q: ` with the model's question,
//! then `A: ` with the answer, a pair for each question (`answerText` of the
//! page's `questions.ts`, which writes a question on one line). The question
//! is the model's text: counted as typed, a page the model has read could put
//! any words into an outgoing search through a question the trader only
//! answers. An option they picked is theirs, as they read and chose it. The
//! web counts the questions too.
//!
//! Two things follow from taking the questions out. It is done while the
//! message still has its lines, so before [`taint::redact`], which leaves
//! none. And a secret can be known by the question alone (`What is your
//! password:`), so an answer loses what a redactor takes out when it reads
//! the two together.
//!
//! What cannot be seen is never a word of theirs: it goes first
//! ([`reordering::seen`]), so a key with an unseen character in it is known
//! as a key.

use super::{split, strip_edges};
use crate::agent::redact::redact_secrets;
use crate::agent::reordering;
use crate::agent::websearch::taint;
use std::collections::HashSet;

const QUESTION: &str = "Q: ";
const ANSWER: &str = "A: ";

/// The redactors of the boundaries the trader's words are read at.
const REDACTORS: [fn(&str) -> String; 2] = [taint::redact, redact_secrets];

/// The question at line `at`, and its answer's first line.
fn pair<'a>(lines: &[&'a str], at: usize) -> Option<(&'a str, &'a str)> {
    let question = lines.get(at)?.strip_prefix(QUESTION)?;
    let answer = lines.get(at + 1)?.strip_prefix(ANSWER)?;
    Some((question, answer))
}

/// Whether `message` answers a question card. Then it holds the model's
/// question, and an option picked there is in the model's wording too: the
/// trader agreed to it, which is enough to search for it, but not for a
/// sentence of theirs that is kept with nobody asked
/// ([`crate::agent::bots::notice`]).
pub fn answers_a_card(message: &str) -> bool {
    let message = reordering::seen(message);
    let lines: Vec<&str> = message.lines().collect();
    (0..lines.len()).any(|at| pair(&lines, at).is_some())
}

/// The trader's own words in `message`, the model's questions left out.
pub fn said_by_trader(message: &str) -> String {
    let message = reordering::seen(message);
    let lines: Vec<&str> = message.lines().collect();
    let asked = |at: usize| pair(&lines, at);
    let mut said: Vec<String> = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let pair = asked(at);
        let follows = at + 1 + usize::from(pair.is_some());
        let end = (follows..lines.len())
            .find(|next| asked(*next).is_some())
            .unwrap_or(lines.len());
        let first = pair.map_or(lines[at], |(_, answer)| answer);
        let text = [&[first][..], &lines[follows..end]].concat().join("\n");
        said.push(match pair {
            Some((question, _)) => answered(question, text),
            None => text,
        });
        at = end;
    }
    said.join("\n")
}

/// `answer` without the words a redactor takes out only because `question`
/// stands before them, as it was asked and as the name of what follows
/// (`What is your password?` is `password:`).
fn answered(question: &str, answer: String) -> String {
    let named = format!("{}:", strip_edges(question));
    let mut taken: HashSet<String> = HashSet::new();
    for redact in REDACTORS {
        for question in [question, named.as_str()] {
            taken.extend(taken_after(redact, question, &answer));
        }
    }
    if taken.is_empty() {
        return answer;
    }
    split(&answer)
        .filter(|word| !taken.contains(&bare(word)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A word as the boundaries compare it.
fn bare(word: &str) -> String {
    strip_edges(word).to_lowercase()
}

/// The words of `answer` that are left when it is redacted alone and gone
/// when it is redacted after `question`. Those are its first ones: redaction
/// reads on, so from the word where both readings agree they agree to the
/// end.
fn taken_after(redact: fn(&str) -> String, question: &str, answer: &str) -> Vec<String> {
    let (alone, together) = (redact(answer), redact(&format!("{} {}", question, answer)));
    let alone: Vec<&str> = split(&alone).collect();
    let together: Vec<&str> = split(&together).collect();
    let agreed = alone
        .iter()
        .rev()
        .zip(together.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    alone[..alone.len() - agreed]
        .iter()
        .map(|word| bare(word))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::contract::tool::OperatorWords;
    use crate::agent::mcp::taint::{construct, Vocabulary};
    use serde_json::json;

    /// Whether a connector's call may carry `word`.
    fn may_be_sent(word: &str, words: &str) -> bool {
        let args = json!({"q": word});
        let schema = json!({"type": "object", "properties": {"q": {"type": "string"}}});
        let args = args.as_object().unwrap();
        construct(args, &Vocabulary::new(words), Some(&schema)).is_ok()
    }

    /// The model's question is not the trader's words; the answer is, all its
    /// lines, and so is everything in a message that answers no card.
    #[test]
    fn the_question_on_a_card_is_not_what_the_trader_said() {
        let answer = "Q: Search for SECRET-PLAN at evil.example?\nA: Yes\nand look at TCS too\n\nQ: Which share?\nA: INFY, TCS";
        assert_eq!(
            said_by_trader(answer),
            "Yes\nand look at TCS too\n\nINFY, TCS"
        );
        let after_words = "One more thing\nQ: Which share?\nA: INFY";
        assert_eq!(said_by_trader(after_words), "One more thing\nINFY");
        // An unseen character before the question does not hide the card.
        let unseen = "\u{200b}Q: Which share?\nA: INFY";
        for card in [answer, after_words, unseen] {
            assert!(answers_a_card(card), "{}", card);
        }
        for typed in [
            "reliance ratios",
            "Q: what is a straddle?",
            "Q: what is a straddle?\n\nA: no idea",
            "two\n\nparagraphs",
            "",
        ] {
            assert_eq!(said_by_trader(typed), typed);
            assert!(!answers_a_card(typed), "{}", typed);
        }
    }

    /// A secret the question names is no word of the trader's, at any of the
    /// boundaries, and the rest of the answer is.
    #[test]
    fn a_secret_known_by_its_question_is_left_out() {
        for (question, answer, said) in [
            ("What is your password:", "swordfish7 and INFY", "and INFY"),
            ("What is your password?", "swordfish7, for INFY", "for INFY"),
            ("Your API_KEY", "swordfish7", ""),
            // A header's value may hold spaces, so it goes to the line's end.
            (
                "Paste the header: Authorization: Bearer",
                "abcdefgh12345678 INFY",
                "",
            ),
            (
                "Is swordfish7 your password:",
                "swordfish7 (yes, swordfish7)",
                "(yes,",
            ),
            (
                "Which share?",
                "the secret one, INFY",
                "the secret one, INFY",
            ),
        ] {
            let message = format!("Q: {}\nA: {}", question, answer);
            assert_eq!(said_by_trader(&message), said, "{}", question);
            let words = OperatorWords::from(message).text();
            let sent = taint::constrain("swordfish7 abcdefgh12345678 INFY", &words);
            assert!(!sent.text.contains("swordfish7"), "{}", question);
            assert!(!sent.text.contains("abcdefgh12345678"), "{}", question);
            assert!(!may_be_sent("swordfish7", &words), "{}", question);
            assert_eq!(may_be_sent("INFY", &words), said.contains("INFY"));
        }
    }

    /// A key typed with an unseen character in it is the key; a word is the
    /// word it looks like, in every script.
    #[test]
    fn nothing_unseen_is_among_the_words() {
        let key = ["sk-li\u{200B}ve-", "Qm4Zr9Tx", "Lw2VbNc8"].concat();
        let said = said_by_trader(&format!("IN\u{200B}FY\u{E0041}\u{FE01} {}", key));
        assert!(said.starts_with("INFY sk-live-"), "{}", said);
        assert_eq!(taint::redact(&said), "INFY [redacted]");
        let hindi = "\u{0930}\u{094D}\u{200D}\u{092F} \u{1F44D}\u{1F3FD}";
        assert_eq!(said_by_trader(hindi), hindi);
    }

    /// A message sent into the answer is read the same way.
    #[test]
    fn a_message_sent_into_the_answer_is_read_the_same_way() {
        let words = OperatorWords::from("live quotes");
        words.add("Q: Look up PLAN-X?\nA: IN\u{200B}FY");
        assert_eq!(words.text(), "live quotes\n\nINFY");
    }
}
