//! Text that leaves OpenAlgo for a chat app or a webhook (the web's
//! `services/agent/outbound.py`).
//!
//! A bot can quote anything it read, and Telegram, WhatsApp, Slack and
//! Discord are outside OpenAlgo. So whatever it says passes here on its way
//! out: every key shape is masked ([`redact_secrets`]), and so are what a
//! text calls a password or a token ([`without_named`]) and the account of
//! the broker that is connected. The chat keeps what was said.
//!
//! SECURITY: a text is looked at twice, as it is written and as it is read
//! once an app has drawn it. As written, neither `AB**1234**` nor `sk\-...`
//! nor an id with a zero-width space inside is an id or a key; to whoever
//! reads the message each of them is (the web looks once). Where the second
//! look finds one, the plain words go out, masked, without the marks.

use crate::agent::also_send::markdown::plain;
use crate::agent::redact::{redact_secrets, REDACTED};
use crate::agent::reordering;
use crate::state::AppState;
use regex::{Captures, Regex, RegexBuilder};
use std::sync::LazyLock;

/// The shortest account id that is looked for: a shorter one is part of too
/// many words and numbers.
const ACCOUNT_CHARS: usize = 4;

/// A value, up to where the text around it goes on; one that is masked by now
/// is taken whole.
const VALUE: &str = r#"(?:\[redacted\]|[^\s'",;}\]]+)"#;

/// What is called a secret where it stands: a name or the words before it,
/// then the value (the web's `utils/logging.py` `SENSITIVE_PATTERNS`, with
/// the names of a trader's own secrets added). Marks of bold or code may
/// stand between the two.
static NAMED: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    let named = concat!(
        "api[ _-]?key[ _-]?pepper|api[ _-]?key|app[ _-]?key|password|passwd|pwd|passphrase",
        "|mpin|totp|access[ _-]?token|enctoken|token[ _-]?id|token|api[ _-]?session",
        "|auth[ _-]?code|authorization|cookie|secret|pepper"
    );
    let told = concat!(
        r"received\s+(?:authorization\s+code|token[ _-]?id)",
        r"|the\s+(?:request\s+token|code)\s+is|oauth\s+callback\s+with\s+code"
    );
    let marks = r#"[\s*_~`'"\\]*"#;
    [
        format!(r"(\bBearer\s+)({VALUE}(?:[ :][\w.\-]{{12,}})*)"),
        format!(r"((?:{told})\s*:?{marks})({VALUE})"),
        format!(r"((?:{named}){marks}[:=]{marks})({VALUE})"),
    ]
    .iter()
    .filter_map(|p| RegexBuilder::new(p).case_insensitive(true).build().ok())
    .collect()
});

/// The sign-in an address carries: `https://name:password@host`.
static IN_ADDRESS: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"://[^/\s@]*:[^/\s]+@").ok());

/// `text` without what it calls a secret itself.
fn without_named(text: &str) -> String {
    let mut text = match IN_ADDRESS.as_ref() {
        Some(sign_in) => sign_in
            .replace_all(text, format!("://{REDACTED}@"))
            .into_owned(),
        None => text.to_string(),
    };
    for pattern in NAMED.iter() {
        let masked = pattern.replace_all(&text, |found: &Captures<'_>| {
            // The marks around a value stay, so the rest is drawn as before.
            let value = &found[2];
            let marks = &value[value.trim_end_matches(['*', '_', '~', '`']).len()..];
            format!("{}{}{}", &found[1], REDACTED, marks)
        });
        text = masked.into_owned();
    }
    text
}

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

    /// Web test/test_agent_report_delivery.py
    /// `test_a_key_value_pair_is_masked`: a password has no shape of its own, so
    /// its name tells.
    #[test]
    fn what_a_text_calls_a_secret_does_not_leave() {
        for (said, left) in [
            (
                "api_key=abc123 and password: hunter22",
                "api_key=[redacted] and password: [redacted]",
            ),
            (
                "**Password:** hunter22, then",
                "**Password:** [redacted], then",
            ),
            (
                "The **API key**: `hunter22` works",
                "The **API key**: `[redacted]` works",
            ),
            (
                r#"{"enctoken":"abc123","mode":"x"}"#,
                r#"{"enctoken":"[redacted]","mode":"x"}"#,
            ),
            ("pass**word**: hunter22", "password: [redacted]"),
            ("password\u{200b}: hunter22", "password: [redacted]"),
            ("Your TOTP = 123456", "Your TOTP = [redacted]"),
            ("the code is 481920", "the code is [redacted]"),
            (
                "Bearer AB1234 abcdefghijkl is sent",
                "Bearer [redacted] is sent",
            ),
            (
                "https://me:hunter22@example.com/x and https://example.com/@me",
                "https://[redacted]@example.com/x and https://example.com/@me",
            ),
        ] {
            assert_eq!(without_secrets(said, ""), left, "{:?}", said);
            assert_eq!(without_secrets(left, ""), left, "once is enough");
        }
        for said in [
            "NIFTY closed at 24,452.30.",
            "Tokens: 1,200 of 4,000 used",
            "Keep your password to yourself.",
            "https://example.com:8080/a@b",
        ] {
            assert_eq!(without_secrets(said, ""), said);
        }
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
