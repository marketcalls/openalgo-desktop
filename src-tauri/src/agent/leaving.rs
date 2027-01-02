//! Text that leaves OpenAlgo for a chat app or a webhook (the web's
//! `services/agent/outbound.py`).
//!
//! A bot can quote anything it read, and Telegram, WhatsApp, Slack and
//! Discord are outside OpenAlgo. So whatever it says passes here on its way
//! out: every key shape is masked ([`redact_secrets`]), and so are what a
//! text calls a password or a token ([`named`]) and the account of
//! the broker that is connected. The chat keeps what was said.
//!
//! SECURITY: a text is looked at twice, as it is written and as it is read
//! once an app has drawn it. As written, neither `AB**1234**` nor `sk\-...`
//! nor an id with a zero-width space inside is an id or a key; to whoever
//! reads the message each of them is (the web looks once). Where the second
//! look finds one, the plain words go out, masked, without the marks.

mod named;

use crate::agent::also_send::markdown::plain;
use crate::agent::redact::{redact_secrets, REDACTED};
use crate::agent::reordering;
use crate::state::AppState;
use named::without_named;
use regex::RegexBuilder;

/// The shortest account id that is looked for: a shorter one is part of too
/// many words and numbers.
const ACCOUNT_CHARS: usize = 4;

/// `text` as it may leave OpenAlgo.
pub fn masked(app: &AppState, text: &str) -> String {
    let account = app.get_broker_session().map(|s| s.user_id.clone());
    without_secrets(text, account.as_deref().unwrap_or(""))
}

/// `text` without a key and without `account`, whichever way it is read.
pub(super) fn without_secrets(text: &str, account: &str) -> String {
    let mask = |text: &str| without_account(&redact_secrets(&without_named(text)), account);
    let written = mask(text);
    let read = as_read(&written);
    let safe = mask(&read);
    if safe == read {
        written
    } else {
        safe
    }
}

/// The words of `text` once an app has drawn it: no mark, no escape and no
/// character that is not seen. The apps draw more than our own layout does
/// (Discord a star inside a word, say), so no sign of a mark is left.
fn as_read(text: &str) -> String {
    let mut words = plain(&reordering::look(text));
    words.retain(|c| !"*~`\\".contains(c));
    words.replace("__", "").replace("||", "")
}

/// `text` without the account id, however it is written, where no letter and
/// no digit stands beside it.
fn without_account(text: &str, account: &str) -> String {
    let account = account.trim();
    if account.chars().count() < ACCOUNT_CHARS {
        return text.to_string();
    }
    let named = RegexBuilder::new(&regex::escape(account))
        .case_insensitive(true)
        .build();
    let Ok(named) = named else {
        return text.replace(account, REDACTED);
    };
    let goes_on = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let mut out = String::with_capacity(text.len());
    let (mut kept, mut from) = (0, 0);
    while let Some(found) = named.find_at(text, from) {
        let apart = !goes_on(text[..found.start()].chars().next_back())
            && !goes_on(text[found.end()..].chars().next());
        if apart {
            out.push_str(&text[kept..found.start()]);
            out.push_str(REDACTED);
            kept = found.end();
            from = found.end();
        } else {
            let first = text[found.start()..].chars().next();
            from = found.start() + first.map_or(1, char::len_utf8);
        }
    }
    out.push_str(&text[kept..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_id_does_not_leave_and_its_likes_stay() {
        for (said, left) in [
            (
                "Account AB1234 (ab1234) holds 1234 SBIN, order XAB12345.",
                "Account [redacted] ([redacted]) holds 1234 SBIN, order XAB12345.",
            ),
            ("_AB1234_ and ab1234_x", "_[redacted]_ and [redacted]_x"),
            (
                "AB1234AB1234 \u{20b9}AB1234",
                "AB1234AB1234 \u{20b9}[redacted]",
            ),
        ] {
            assert_eq!(without_account(said, "AB1234"), left);
        }
        assert_eq!(without_account("XAB-AB-AB.", "AB-AB"), "XAB-[redacted].");
        assert_eq!(without_account("1 lot of 12", "12"), "1 lot of 12");
        assert_eq!(without_account("nothing known", ""), "nothing known");
    }

    /// An ordinary text keeps its marks; one that reads as the id or as a
    /// key goes out as its plain words, without it.
    #[test]
    fn what_reads_as_a_secret_does_not_leave_either() {
        let key = ["sk", "-", "abcdefghijklmnopqrstuvwx"].concat();
        for said in [
            "**SBIN** is at _812.50_, up 1\\.2%, and `AB` `1234` too.",
            "| Item | Value |\n|---|---|\n| Cash | 5_000 |",
            "5*6 || 2**3, ~100",
        ] {
            assert_eq!(without_secrets(said, "AB1234"), said);
        }
        for (said, left) in [
            ("In AB**1234** now", "In [redacted] now"),
            ("In **AB**1234 _now_", "In [redacted] now"),
            ("In AB\\*\\*1234\\*\\* now", "In [redacted] now"),
            ("In AB*1234* now", "In [redacted] now"),
            ("In AB__1234__ now", "In [redacted] now"),
            ("In AB||1234|| now", "In [redacted] now"),
            ("In AB\u{200b}1234 now", "In [redacted] now"),
            ("In AB\u{00ad}12\u{2060}34 now", "In [redacted] now"),
            ("In *\u{200b}*AB1234 now", "In *\u{200b}*[redacted] now"),
        ] {
            assert_eq!(without_secrets(said, "AB1234"), left, "{:?}", said);
        }
        let escaped = key.replace('-', "\\-");
        assert_eq!(without_secrets(&escaped, ""), REDACTED);
        assert_eq!(without_secrets("In AB\\_1234", "AB_1234"), "In [redacted]");
    }
}
