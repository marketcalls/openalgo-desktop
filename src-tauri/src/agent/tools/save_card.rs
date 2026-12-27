//! The approval card of a save (web `services/agent/approval_views.py`).
//!
//! The trader approves a script or a workflow by reading it, so its card
//! shows the whole text exactly as the save writes it. What the card cannot
//! show, or shows changed, it says in a sentence (`hidden`) and names as
//! unshown, which keeps Approve off. The save refuses the same things on
//! its own, so an approval sent past the page still saves nothing.

use crate::agent::contract::tool::Card;
use crate::agent::reordering;
use serde_json::{json, Map, Value};

/// One save's card as it is drawn up.
#[derive(Debug, Default)]
pub struct SaveCard {
    shown: Map<String, Value>,
    hidden: Vec<String>,
    unshown: Vec<String>,
}

impl SaveCard {
    /// Show `value` under `field`.
    pub fn show(&mut self, field: &str, value: impl Into<Value>) {
        self.shown.insert(field.into(), value.into());
    }

    /// Keep Approve off for `field` and tell the trader why.
    pub fn hide(&mut self, field: &str, sentence: String) {
        self.hidden.push(sentence);
        if !self.unshown.iter().any(|f| f == field) {
            self.unshown.push(field.into());
        }
    }

    /// `text` as the card shows it: any character that changes the order it
    /// reads in is written out, and keeps Approve off.
    pub fn legible(&mut self, field: &str, text: &str) -> String {
        let Some(place) = reordering::first(text) else {
            return text.to_string();
        };
        self.hide(
            field,
            format!(
                "The {} holds an invisible character that changes the order the text reads in ({}). It is written out here, and it cannot be saved: reject this and ask for the {} without it.",
                field, place, field
            ),
        );
        reordering::visible(text)
    }

    /// Say `field` is over the save's limit, instead of showing it.
    pub fn too_long(&mut self, field: &str, size: usize, limit: usize, unit: &str) {
        self.hide(
            field,
            format!(
                "The {} is {} {}, over the {} that can be saved, so it is not shown here. Reject this and ask for a shorter one.",
                field, size, unit, limit
            ),
        );
    }

    pub fn done(mut self) -> Card {
        self.shown.insert("hidden".into(), json!(self.hidden));
        Card {
            args: self.shown,
            unshown: self.unshown,
        }
    }
}
