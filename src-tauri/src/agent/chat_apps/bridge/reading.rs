//! What an answer's frames say to somebody who reads text only (the web's
//! `chat_bridge.Reading`).

use super::files::Files;
use crate::agent::backtest::card;
use crate::agent::contract::frames::{CardQuestion, DoneReason, Frame};
use crate::agent::contract::viz::DATA_VIEW_KIND;
use crate::agent::data::text::of_view;
use crate::agent::run::recorder::{break_after_step, SIGN_IN_CARD};
use crate::agent::switches::{chat_app_line, SETTING_CARD};
use bytes::Bytes;

const NO_ANSWER: &str = "The bot ended without an answer.";
const DRAWN: &str = "This answer also has a chart or view, which shows in OpenAlgo's chat.";

/// What goes to the app before the answer is over.
#[derive(Debug, PartialEq)]
pub(super) enum Said {
    Words(String),
    /// The answer waits for the trader's approval.
    Asks {
        run_id: String,
        /// The chat's approval level in words.
        level: Option<String>,
    },
}

/// An answer, gathered as it comes.
#[derive(Default)]
pub(super) struct Reading {
    text: String,
    /// A tool ran since the last words.
    step_since_text: bool,
    questions: Vec<String>,
    settings: Vec<String>,
    /// The views of what it read and the backtests it ran, as text.
    views: Vec<String>,
    /// Where the trader opens the app, for a backtest's own page.
    address: String,
    /// What a connector made for it, which goes as files.
    files: Files,
    drawn: bool,
    error: Option<String>,
    /// Something went to the app already.
    told: bool,
    cancelled: bool,
}

/// The frames of what a follower reads at once; a heartbeat is none.
fn frames_in(chunk: &Bytes) -> Vec<Frame> {
    let text = String::from_utf8_lossy(chunk);
    let events = text.split("\n\n").filter_map(|e| e.strip_prefix("data: "));
    events
        .filter_map(|json| serde_json::from_str(json).ok())
        .collect()
}

/// The questions the bot asked, their options numbered, to answer in a reply.
fn question_lines(questions: &[CardQuestion]) -> String {
    let mut lines = Vec::new();
    for asked in questions {
        lines.push(asked.question.trim().to_string());
        let options = asked.options.iter().enumerate();
        lines.extend(options.map(|(i, option)| format!("{}. {}", i + 1, option.label)));
    }
    lines.retain(|line| !line.is_empty());
    lines.join("\n")
}

impl Reading {
    /// An answer nothing is known of yet, in the app at `address`.
    pub(super) fn of_app_at(address: String) -> Self {
        Self {
            address,
            ..Self::default()
        }
    }

    /// Read on; what goes to the app now.
    pub(super) fn take(&mut self, chunk: &Bytes) -> Vec<Said> {
        frames_in(chunk)
            .into_iter()
            .flat_map(|frame| self.read(frame))
            .collect()
    }

    fn read(&mut self, frame: Frame) -> Vec<Said> {
        match frame {
            Frame::Start {
                conversation_id, ..
            } => self.files.are_of(&conversation_id),
            Frame::Token { delta } if !delta.is_empty() => {
                if std::mem::take(&mut self.step_since_text) {
                    self.text.push_str(break_after_step(&self.text, &delta));
                }
                self.text.push_str(&delta);
            }
            Frame::ToolStart { .. } => self.step_since_text = true,
            Frame::Question { questions, .. } => self.questions.push(question_lines(&questions)),
            Frame::Viz { kind, spec, .. } if kind == SETTING_CARD => {
                let line = chat_app_line(&spec).filter(|line| !self.settings.contains(line));
                self.settings.extend(line);
            }
            Frame::Viz {
                kind, spec, title, ..
            } if kind == DATA_VIEW_KIND => self.views.push(of_view(&spec, &title)),
            Frame::Viz { kind, spec, .. } if kind == card::KIND => {
                self.views.push(card::chat_line(&spec, &self.address));
            }
            Frame::Viz { kind, .. } => self.drawn |= kind != SIGN_IN_CARD,
            Frame::Ui { .. } => self.drawn = true,
            Frame::Media { items, .. } => self.files.add(&items),
            Frame::Error { message, .. } => self.error = Some(message),
            Frame::Done { reason } => self.cancelled = reason == DoneReason::Cancelled,
            // What follows is a new answer, to a message sent from the page.
            Frame::Steered { .. } => return self.so_far(),
            Frame::Confirm { run_id, level, .. } => {
                let mut said = self.so_far();
                said.push(Said::Asks { run_id, level });
                self.told = true;
                return said;
            }
            _ => {}
        }
        Vec::new()
    }

    /// The words up to here, so that what comes next reads after them.
    fn so_far(&mut self) -> Vec<Said> {
        let text = std::mem::take(&mut self.text).trim().to_string();
        if text.is_empty() {
            return Vec::new();
        }
        self.told = true;
        vec![Said::Words(text)]
    }

    /// The files that follow its words.
    pub(super) fn files(&self) -> Files {
        self.files.clone()
    }

    /// What is left to say at the end. An answer that was stopped before it
    /// said anything has nothing: whoever stopped it knows. One that is a file
    /// needs no words.
    pub(super) fn rest(self) -> Option<String> {
        let mut parts = vec![self.text.trim().to_string()];
        parts.extend(self.questions);
        parts.extend(self.settings);
        parts.extend(self.views);
        parts.extend(self.drawn.then(|| DRAWN.to_string()));
        parts.extend(self.error);
        parts.retain(|part| !part.is_empty());
        if parts.is_empty() {
            let is_silent = !self.told && !self.cancelled && self.files.is_empty();
            return is_silent.then(|| NO_ANSWER.to_string());
        }
        Some(parts.join("\n\n"))
    }
}

#[cfg(test)]
mod tests;
