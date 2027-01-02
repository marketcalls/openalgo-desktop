//! The key a run's requests were sent with, kept out of what the provider
//! says back: out of the log, the stored answer and the page.
//!
//! A provider may quote the key it was sent, in a refusal or, behind a
//! gateway, in the answer itself, and no pattern knows every key
//! ([`crate::agent::redact`]). So the key is noted when a request takes it,
//! and that one is looked for: by the time the provider answers, the saved
//! key may be another.

use crate::agent::contract::model::{ModelError, ProviderAuth, ProviderCredentials, ResolvedModel};
use crate::agent::redact::{redact_text, REDACTED};
use crate::security::Secret;
use async_trait::async_trait;
use genai::chat::{ContentPart, MessageContent};
use parking_lot::Mutex;
use regex::Regex;
use serde_json::Value;
use std::sync::{Arc, LazyLock};

/// The shortest key that is cut out of a text. A shorter one is found in
/// ordinary words, and what is left around it would give it away.
const MIN_CUT: usize = 8;

/// What the log says for a message that quotes a key too short to cut out.
pub const QUOTES_KEY: &str = "Its message is not logged, because the API key is in it.";

/// What the log says for a message no key can be looked for in.
pub const NOT_COMPARED: &str =
    "Its message is not logged, because the API key could not be looked for in it.";

/// Why a provider's message cannot be told.
#[derive(Debug, PartialEq)]
pub enum Untold {
    /// It quotes a key too short to cut out.
    QuotesKey,
    /// Nothing was sent, so there is no key to look for in it.
    NotCompared,
}

/// A key as a provider shortens it itself (`sk-proj-****abcd`).
static MASKED: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r#"[^\s"']*\*{3,}[^\s"']*"#).ok());

/// What the last request took.
enum Sent {
    Nothing,
    /// The model has no key (a local server).
    Keyless,
    Key(Secret),
}

/// A model's credentials, noting the key each request takes.
pub struct SentKey {
    credentials: Arc<dyn ProviderCredentials>,
    sent: Mutex<Sent>,
}

#[async_trait]
impl ProviderCredentials for SentKey {
    async fn fetch(&self) -> Result<ProviderAuth, ModelError> {
        let auth = self.credentials.fetch().await?;
        *self.sent.lock() = match &auth.key {
            Some(key) if !key.is_empty() => Sent::Key(key.clone()),
            _ => Sent::Keyless,
        };
        Ok(auth)
    }
}

impl SentKey {
    fn new(credentials: Arc<dyn ProviderCredentials>) -> SentKey {
        SentKey {
            credentials,
            sent: Mutex::new(Sent::Nothing),
        }
    }

    /// Nothing sent yet (a test of what is told beside the key).
    #[cfg(test)]
    pub(crate) fn unsent() -> SentKey {
        SentKey::new(Arc::new(crate::agent::contract::model::NoCredentials))
    }

    /// `model`, the key of each of its requests noted.
    pub fn watch(mut model: ResolvedModel) -> (ResolvedModel, Arc<SentKey>) {
        let sent = Arc::new(SentKey::new(model.credentials.clone()));
        model.credentials = sent.clone();
        (model, sent)
    }

    /// The key as JSON writes it, and as it is: how a provider may quote it.
    /// Empty for a model without one; none while nothing was sent.
    fn forms(&self) -> Option<Vec<Secret>> {
        let sent = self.sent.lock();
        let key = match &*sent {
            Sent::Nothing => return None,
            Sent::Keyless => return Some(Vec::new()),
            Sent::Key(key) => key,
        };
        let written = Value::from(key.expose()).to_string();
        let escaped = written
            .strip_prefix('"')
            .and_then(|w| w.strip_suffix('"'))
            .unwrap_or_default();
        let mut forms = vec![key.clone()];
        if escaped != key.expose() {
            forms.insert(0, Secret::new(escaped));
        }
        Some(forms)
    }

    /// Whether `now` is the key the last request took, or none both times.
    /// A request that took nothing says nothing about a key.
    pub fn is_still(&self, now: Option<&Secret>) -> bool {
        match &*self.sent.lock() {
            Sent::Nothing => true,
            Sent::Keyless => now.is_none(),
            Sent::Key(key) => now.is_some_and(|now| now.expose() == key.expose()),
        }
    }

    /// What the log keeps of a refusal: the provider's words, or why not.
    pub fn logged(&self, text: &str) -> String {
        self.told(text).unwrap_or_else(|why| match why {
            Untold::QuotesKey => QUOTES_KEY.into(),
            Untold::NotCompared => NOT_COMPARED.into(),
        })
    }

    /// A provider's words with the key, and what looks like one, taken out
    /// before they are cut short.
    pub fn told(&self, text: &str) -> Result<String, Untold> {
        let forms = self.forms().ok_or(Untold::NotCompared)?;
        let mut text = text.to_string();
        for form in &forms {
            if form.len() >= MIN_CUT {
                text = text.replace(form.expose(), REDACTED);
            } else if text.contains(form.expose()) {
                return Err(Untold::QuotesKey);
            }
        }
        if let Some(masked) = MASKED.as_ref().filter(|_| !forms.is_empty()) {
            text = masked.replace_all(&text, REDACTED).into_owned();
        }
        Ok(redact_text(&text))
    }

    /// Takes the key out of what the last request streams back. A key too
    /// short to cut out is left: an answer about Ollama is not blanked for a
    /// local server's key `ollama`.
    pub fn cover(&self) -> Cover {
        let mut forms = self.forms().unwrap_or_default();
        forms.retain(|form| form.len() >= MIN_CUT);
        Cover {
            forms,
            held: String::new(),
        }
    }

    /// A whole answer without the key: its prose, and the calls it asks for,
    /// from which a card, an order and the stored run are made. A
    /// provider's opaque blocks go back to it as they came.
    pub fn cover_answer(&self, mut answer: MessageContent) -> MessageContent {
        let mut cover = self.cover();
        for part in answer.iter_mut() {
            match part {
                ContentPart::Text(text) | ContentPart::ReasoningContent(text) => {
                    *text = cover.whole(text);
                }
                ContentPart::ToolCall(call) => {
                    call.call_id = cover.cut(&call.call_id);
                    call.fn_name = cover.cut(&call.fn_name);
                    call.fn_arguments = cover.value(std::mem::take(&mut call.fn_arguments));
                }
                _ => {}
            }
        }
        answer
    }
}

/// A streamed text with the key taken out. A key can arrive in pieces, so
/// an end that may be its beginning is held until the next piece tells.
pub struct Cover {
    forms: Vec<Secret>,
    held: String,
}

impl Cover {
    /// For a text that may hold this key.
    #[cfg(feature = "desktop")]
    pub fn of(key: Secret) -> Self {
        Self {
            forms: vec![key],
            held: String::new(),
        }
    }

    fn cut(&self, text: &str) -> String {
        self.forms.iter().fold(text.to_string(), |text, form| {
            text.replace(form.expose(), REDACTED)
        })
    }

    /// The next piece of the text; what of it can be shown now.
    pub fn push(&mut self, piece: &str) -> String {
        self.held.push_str(piece);
        let mut text = self.cut(&self.held);
        let held = self.forms.iter().map(|form| begun(&text, form.expose()));
        let held = held.max().unwrap_or(0);
        self.held = text.split_off(text.len() - held);
        text
    }

    /// The text has ended: what was held, unless it is a good part of the
    /// key.
    pub fn finish(&mut self) -> String {
        let held = std::mem::take(&mut self.held);
        if held.len() >= MIN_CUT {
            REDACTED.into()
        } else {
            held
        }
    }

    fn whole(&mut self, text: &str) -> String {
        let mut shown = self.push(text);
        shown.push_str(&self.finish());
        shown
    }

    pub fn value(&self, value: Value) -> Value {
        match value {
            Value::String(s) => Value::String(self.cut(&s)),
            Value::Array(items) => items.into_iter().map(|v| self.value(v)).collect(),
            Value::Object(fields) => fields
                .into_iter()
                .map(|(name, v)| (self.cut(&name), self.value(v)))
                .collect(),
            other => other,
        }
    }
}

/// How many bytes at the end of `text` are a beginning of `key`.
fn begun(text: &str, key: &str) -> usize {
    key.char_indices()
        .rev()
        .map(|(at, _)| at)
        .find(|at| text.ends_with(&key[..*at]))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::testing::fake_model;

    const KEY: &str = "plum-cart-77";

    /// The saved key, changed by the time it is read again.
    struct Changing(Mutex<Vec<Option<&'static str>>>);

    #[async_trait]
    impl ProviderCredentials for Changing {
        async fn fetch(&self) -> Result<ProviderAuth, ModelError> {
            Ok(ProviderAuth {
                key: self.0.lock().remove(0).map(Secret::from),
                headers: Vec::new(),
            })
        }
    }

    /// The key of a request that has taken `key`.
    async fn sent(key: Option<&'static str>) -> Arc<SentKey> {
        let mut model = fake_model(
            "http://127.0.0.1:9/v1/",
            genai::adapter::AdapterKind::OpenAI,
        );
        model.credentials = Arc::new(Changing(Mutex::new(vec![key, Some("another-key")])));
        let (model, sent) = SentKey::watch(model);
        let auth = model.credentials.fetch().await.unwrap();
        assert_eq!(auth.key.as_ref().map(|k| k.expose()), key);
        sent
    }

    #[tokio::test]
    async fn the_log_hides_the_key_that_was_sent() {
        let known = sent(Some(KEY)).await;
        assert_eq!(
            known.logged("No account for plum-cart-77 here"),
            "No account for [redacted] here"
        );
        assert_eq!(
            known.logged("Incorrect API key: plum-c****77. See the docs."),
            "Incorrect API key: [redacted] See the docs."
        );
        let long = format!("{}{}", "x ".repeat(996), KEY);
        assert!(
            !known.logged(&long).contains("plum"),
            "taken out before the text is cut short"
        );
        let quoted = sent(Some("plum\"cart\\77")).await;
        assert_eq!(
            quoted.logged(r#"refused: plum"cart\77 {"key":"plum\"cart\\77"}"#),
            r#"refused: [redacted] {"key":"[redacted]"}"#
        );
    }

    #[tokio::test]
    async fn the_log_says_when_a_message_cannot_be_shown() {
        let short = sent(Some("plum7")).await;
        assert_eq!(short.logged("no account for plum7"), QUOTES_KEY);
        assert_eq!(short.logged("connection refused"), "connection refused");
        let keyless = sent(None).await;
        assert_eq!(keyless.logged("model not found"), "model not found");
        assert_eq!(SentKey::unsent().logged("model not found"), NOT_COMPARED);
    }

    #[tokio::test]
    async fn the_key_that_was_sent_is_known_from_another() {
        let (key, other) = (Secret::from(KEY), Secret::from("another-key"));
        let known = sent(Some(KEY)).await;
        assert!(known.is_still(Some(&key)));
        assert!(!known.is_still(Some(&other)) && !known.is_still(None));
        let keyless = sent(None).await;
        assert!(keyless.is_still(None) && !keyless.is_still(Some(&key)));
        assert!(SentKey::unsent().is_still(Some(&key)));
    }

    /// However the provider cuts its answer into pieces.
    #[tokio::test]
    async fn a_key_streamed_in_pieces_is_hidden() {
        let known = sent(Some(KEY)).await;
        let text = "The key plum-cart-77 is a plum.";
        for first in 0..text.len() {
            for second in first..text.len() {
                let mut cover = known.cover();
                let mut shown = String::new();
                for piece in [&text[..first], &text[first..second], &text[second..]] {
                    shown.push_str(&cover.push(piece));
                    assert!(!shown.contains("plum-c"), "{}", shown);
                }
                shown.push_str(&cover.finish());
                assert_eq!(shown, "The key [redacted] is a plum.");
            }
        }
    }

    #[tokio::test]
    async fn an_answer_loses_nothing_but_the_key() {
        let known = sent(Some(KEY)).await;
        let mut cover = known.cover();
        assert_eq!(cover.push("Buy INFY"), "Buy INFY", "nothing is held back");
        assert_eq!(cover.push(" at a plum"), " at a ");
        assert_eq!(cover.finish(), "plum", "an end that was no key");
        assert_eq!(cover.push("It is plum-cart-7"), "It is ");
        assert_eq!(cover.finish(), REDACTED, "an answer cut off in the key");
        for key in [None, Some("ollama")] {
            let mut cover = sent(key).await.cover();
            assert_eq!(cover.push("Run ollama"), "Run ollama");
            assert_eq!(cover.finish(), "");
        }
    }
}
