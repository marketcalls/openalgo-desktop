//! Where a run's frames go: onto the answer's tape, which the pages follow
//! ([`super::tape`]), and into the turn's recorder.
//!
//! Writing never waits: a page that reads slowly, or has left, does not
//! hold the run up, and the tape is bounded.

use super::recorder::TurnRecorder;
use super::tape::LiveTurn;
use crate::agent::contract::frames::Frame;
use std::sync::Arc;

pub struct FrameOut {
    turn: Arc<LiveTurn>,
    pub recorder: TurnRecorder,
}

impl FrameOut {
    pub fn new(turn: Arc<LiveTurn>) -> FrameOut {
        FrameOut {
            turn,
            recorder: TurnRecorder::default(),
        }
    }

    /// Record the frame and show it to whoever follows.
    pub fn send(&mut self, frame: Frame) {
        self.recorder.observe(&frame);
        self.turn.push(&frame);
    }

    /// The answer these frames belong to.
    pub fn turn(&self) -> &LiveTurn {
        &self.turn
    }
}
