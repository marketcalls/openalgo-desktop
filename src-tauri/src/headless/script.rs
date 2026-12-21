//! The terminal of `setup`, `reset` and `two-factor` in tests: answers
//! typed in order, with what was asked and told kept.

use super::terminal::Terminal;
use crate::security::{totp, Secret};
use std::collections::VecDeque;

/// An answer standing for the code the authenticator shown last shows now.
pub(super) const CODE: &str = "<code from the app>";
/// What the code prompt asks.
pub(super) const CODE_ASKED: &str = "The 6-digit code the app shows: ";
/// What the two-factor question asks.
pub(super) const OFFER_ASKED: &str =
    "Turn on two-factor sign-in with an authenticator app now? [y/N]: ";
/// What the password prompt of `two-factor` asks.
pub(super) const PASSWORD_ASKED: &str = "The account's password (not shown): ";

/// Answers typed in order; what was asked and told is kept.
#[derive(Default)]
pub(super) struct Script {
    answers: VecDeque<String>,
    pub asked: Vec<String>,
    pub told: Vec<String>,
}

impl Script {
    pub fn new(answers: &[&str]) -> Self {
        Self {
            answers: answers.iter().map(|a| a.to_string()).collect(),
            ..Default::default()
        }
    }

    fn next(&mut self, prompt: &str) -> Result<String, String> {
        self.asked.push(prompt.to_string());
        let answer = self
            .answers
            .pop_front()
            .ok_or_else(|| "the input ended".to_string())?;
        Ok(if answer == CODE {
            self.code_now()
        } else {
            answer
        })
    }

    /// The key of the authenticator shown last.
    pub fn shown_key(&self) -> String {
        let line = self
            .told
            .iter()
            .rev()
            .find_map(|t| t.split_once("with this key: ").map(|(_, rest)| rest))
            .expect("no authenticator was shown");
        line.lines().next().unwrap().trim().to_string()
    }

    /// The code an authenticator app with [`Self::shown_key`] shows now.
    fn code_now(&self) -> String {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        totp::generate(&self.shown_key(), now).unwrap()
    }
}

impl Terminal for Script {
    fn line(&mut self, prompt: &str) -> Result<String, String> {
        self.next(prompt)
    }

    fn secret(&mut self, prompt: &str) -> Result<Secret, String> {
        self.next(prompt).map(Secret::new)
    }

    fn tell(&mut self, text: &str) {
        self.told.push(text.to_string());
    }
}
