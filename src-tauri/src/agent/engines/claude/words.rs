//! What Claude Code says when it cannot answer: signed out, its plan's limit,
//! or its maker's service. The codes it sends are looked at first, its words
//! for a version that sends none.

use crate::agent::engines::protocol::Failure;
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

static SIGNED_OUT: LazyLock<Option<Regex>> = LazyLock::new(|| {
    let words = [
        r"\b(?:40[13]|unauthorized|forbidden|invalid api key|missing bearer)\b",
        r"\b(?:authentication required|not logged in|logged out)\b",
        r"\boauth\b.{0,40}\b(?:expired|revoked)\b",
    ];
    Regex::new(&format!("(?i){}", words.join("|"))).ok()
});

static LIMIT: LazyLock<Option<Regex>> = LazyLock::new(|| {
    let words = [
        r"\busage limit\b",
        r"\breached your (?:specified )?(?:API )?usage limits\b",
        r"\bhit your (?:[\w'’-]+ ){0,3}(?:limit|budget)\b",
        r"\b(?:weekly|daily|monthly|subscription|usage|session|5-hour) limit reached\b",
        r"\bout of (?:usage(?: credits)?|extra usage|credits)\b",
    ];
    Regex::new(&format!("(?i){}", words.join("|"))).ok()
});

fn says(words: &LazyLock<Option<Regex>>, text: &str) -> bool {
    words.as_ref().is_some_and(|words| words.is_match(text))
}

/// The plan has refused the account, as a `rate_limit_event` has it: when
/// that ends, or `Some(None)` where it does not say.
pub fn refused(line: &Value) -> Option<Option<i64>> {
    let info = &line["rate_limit_info"];
    let refused = info["status"] == "rejected" && info["isUsingOverage"] != true;
    refused.then(|| {
        let ends = info["resetsAt"].as_f64().map(|at| at as i64);
        ends.filter(|at| *at > 0)
    })
}

/// What failed, from a line that says so and its text. `limit` is what
/// [`refused`] said before.
pub fn failure(line: &Value, text: &str, limit: Option<Option<i64>>) -> Failure {
    let limited = line["api_error"] == "usage_limit_reached" || says(&LIMIT, text);
    if let Some(ends) = limit.or(limited.then_some(None)) {
        return Failure::Limit(ends);
    }
    if line["error"] == "authentication_failed" || says(&SIGNED_OUT, text) {
        return Failure::SignedOut;
    }
    Failure::Provider(text.to_string())
}

/// What an error `result` says went wrong: its errors, its text, or its kind.
pub fn of_result(line: &Value) -> String {
    let named: Vec<&str> = line["errors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .collect();
    if !named.is_empty() {
        return named.join("; ");
    }
    if let Some(text) = line["result"].as_str().filter(|t| !t.trim().is_empty()) {
        return text.to_string();
    }
    let kind = line["subtype"].as_str().filter(|kind| *kind != "success");
    let kind = kind.or(line["terminal_reason"].as_str());
    format!("it ended with an error ({})", kind.unwrap_or("unknown"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_it_says_is_told_apart() {
        let of = |text: &str| failure(&json!({}), text, None);
        for text in [
            "Not logged in · Please run /login",
            "OAuth token has expired",
            "401 unauthorized",
        ] {
            assert_eq!(of(text), Failure::SignedOut, "{text}");
        }
        for text in [
            "You've hit your weekly limit",
            "Claude usage limit reached",
            "You're out of extra usage",
        ] {
            assert_eq!(of(text), Failure::Limit(None), "{text}");
        }
        for text in ["Overloaded", "You are not limited", "OAuth is fine"] {
            assert_eq!(of(text), Failure::Provider(text.into()), "{text}");
        }
        let coded = json!({"error": "authentication_failed"});
        assert_eq!(failure(&coded, "No", None), Failure::SignedOut);
        let coded = json!({"api_error": "usage_limit_reached"});
        assert_eq!(failure(&coded, "No", None), Failure::Limit(None));
        assert_eq!(
            failure(&json!({}), "No", Some(Some(9))),
            Failure::Limit(Some(9))
        );
    }

    #[test]
    fn only_a_refused_plan_is_a_limit() {
        let event = |info: Value| refused(&json!({ "rate_limit_info": info }));
        let rejected = json!({"status": "rejected", "resetsAt": 1_767_325_500});
        assert_eq!(event(rejected), Some(Some(1_767_325_500)));
        assert_eq!(event(json!({"status": "rejected"})), Some(None));
        assert_eq!(event(json!({"status": "allowed_warning"})), None);
        let extra = json!({"status": "rejected", "isUsingOverage": true});
        assert_eq!(event(extra), None);
    }

    #[test]
    fn an_error_result_gives_its_best_words() {
        let all = json!({"errors": ["one", " ", "two"], "result": "three"});
        assert_eq!(of_result(&all), "one; two");
        assert_eq!(of_result(&json!({"result": "three"})), "three");
        assert_eq!(
            of_result(&json!({"subtype": "error_max_turns"})),
            "it ended with an error (error_max_turns)"
        );
    }
}
