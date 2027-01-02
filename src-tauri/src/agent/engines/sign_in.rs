//! Whether an engine is signed in, as its own program says. OpenAlgo never
//! reads, copies or looks for a sign-in: it asks the program, and the trader
//! signs in to it in a terminal.

use super::protocol::one_line;
use serde_json::{json, Value};

/// How an engine is asked.
#[derive(Debug)]
pub struct Asks {
    pub args: &'static [&'static str],
    /// Its answer, from what it wrote.
    pub read: fn(&str) -> SignIn,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SignIn {
    /// It did not say.
    #[default]
    Unknown,
    Out,
    In(Account),
}

/// Who pays for its answers.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Account {
    pub email: Option<String>,
    pub organization: Option<String>,
    /// Billed per token by a key, and not by a plan.
    pub by_key: bool,
}

impl Account {
    /// Its name on the page.
    pub fn label(&self) -> Option<String> {
        self.email.clone().or_else(|| self.organization.clone())
    }

    pub fn method(&self) -> &'static str {
        match self.by_key {
            true => "api_key",
            false => "subscription",
        }
    }
}

impl SignIn {
    /// What a safety test was made under. Another account can bring settings
    /// of its organization along, so it is another test. Nothing of the
    /// account can be read back from what is kept ([`super::approved`]).
    pub fn state(&self) -> Value {
        match self {
            Self::Unknown => json!("unknown"),
            Self::Out => json!("out"),
            Self::In(a) => json!([a.email, a.organization, a.by_key]),
        }
    }
}

/// `claude auth status --json`: only `loggedIn` decides.
pub fn of_claude(text: &str) -> SignIn {
    let Ok(said) = serde_json::from_str::<Value>(text) else {
        return SignIn::Unknown;
    };
    let named = |name: &str, most: usize| {
        let text = one_line(said[name].as_str()?, most);
        (!text.is_empty()).then_some(text)
    };
    match said["loggedIn"].as_bool() {
        None => SignIn::Unknown,
        Some(false) => SignIn::Out,
        Some(true) => SignIn::In(Account {
            email: named("email", 254).filter(|email| email.contains('@')),
            organization: named("orgName", 160),
            by_key: said["authMethod"] == "api_key",
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_says_who_is_signed_in() {
        let who = json!({"loggedIn": true, "email": "a@example.com", "orgName": "Desk\n1",
            "authMethod": "claude.ai"});
        let SignIn::In(account) = of_claude(&who.to_string()) else {
            panic!("not signed in");
        };
        assert_eq!(account.label().as_deref(), Some("a@example.com"));
        assert_eq!(account.organization.as_deref(), Some("Desk 1"));
        assert_eq!(account.method(), "subscription");
        let key = of_claude(r#"{"loggedIn": true, "authMethod": "api_key", "email": "none"}"#);
        assert!(matches!(&key, SignIn::In(a) if a.by_key && a.email.is_none()));
        assert_eq!(of_claude(r#"{"loggedIn": false}"#), SignIn::Out);
        for unknown in ["", "Not logged in", "{}", r#"{"loggedIn": "yes"}"#] {
            assert_eq!(of_claude(unknown), SignIn::Unknown, "{unknown}");
        }
        assert_ne!(key.state(), SignIn::Out.state());
    }
}
