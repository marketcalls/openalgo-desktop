//! Text that leaves OpenAlgo for a chat app or a webhook (the web's
//! `services/agent/outbound.py`).
//!
//! A bot can quote anything it read, and Telegram, WhatsApp, Slack and
//! Discord are outside OpenAlgo. So whatever it says passes here on its way
//! out: every key shape is masked ([`redact_secrets`]), and so is the
//! account of the broker that is connected. The chat keeps what was said.

use crate::agent::redact::{redact_secrets, REDACTED};
use crate::state::AppState;

/// The shortest account id that is looked for: a shorter one is part of too
/// many words and numbers.
const ACCOUNT_CHARS: usize = 4;

/// `text` as it may leave OpenAlgo.
pub fn masked(app: &AppState, text: &str) -> String {
    let account = app.get_broker_session().map(|s| s.user_id.clone());
    without_account(&redact_secrets(text), account.as_deref().unwrap_or(""))
}

/// `text` without the account id, however it is written, where it stands as
/// a word of its own.
fn without_account(text: &str, account: &str) -> String {
    let account = account.trim();
    if account.chars().count() < ACCOUNT_CHARS {
        return text.to_string();
    }
    let pattern = format!(r"(?i)\b{}\b", regex::escape(account));
    match regex::Regex::new(&pattern) {
        Ok(account) => account.replace_all(text, REDACTED).into_owned(),
        Err(_) => text.replace(account, REDACTED),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_id_does_not_leave_and_its_likes_stay() {
        let said = "Account AB1234 (ab1234) holds 1234 SBIN, order XAB12345.";
        assert_eq!(
            without_account(said, "AB1234"),
            "Account [redacted] ([redacted]) holds 1234 SBIN, order XAB12345."
        );
        assert_eq!(without_account("1 lot of 12", "12"), "1 lot of 12");
        assert_eq!(without_account("nothing known", ""), "nothing known");
    }
}
