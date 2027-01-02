//! Where a run's frames go: onto the answer's tape, which the pages follow
//! ([`super::tape`]), into the turn's recorder, and past the live line
//! ([`super::status`]), whose own frames go on the tape only.
//!
//! Writing never waits: a page that reads slowly, or has left, does not
//! hold the run up, and the tape is bounded.

use super::recorder::TurnRecorder;
use super::status::{Shown, TurnStatus};
use super::tape::LiveTurn;
use crate::agent::contract::frames::Frame;
use crate::agent::events;
use crate::agent::tools::phrases::Working;
use crate::state::AppState;
use parking_lot::Mutex;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::{interval, Instant, MissedTickBehavior};

/// How often a status held back by its gap is looked at while the model is
/// quiet.
const BEAT: Duration = Duration::from_millis(500);

pub struct FrameOut {
    live: Arc<Live>,
    pub recorder: TurnRecorder,
}

impl FrameOut {
    pub fn new(app: Arc<AppState>, turn: Arc<LiveTurn>) -> FrameOut {
        FrameOut {
            live: Arc::new(Live {
                app,
                turn,
                status: Mutex::default(),
            }),
            recorder: TurnRecorder::default(),
        }
    }

    /// Record the frame and show it to whoever follows.
    pub fn send(&mut self, frame: Frame) {
        self.show(frame, None);
    }

    /// [`FrameOut::send`] for the start of a call, which does `doing`.
    pub fn send_start(&mut self, frame: Frame, doing: Working) {
        self.show(frame, Some(doing));
    }

    fn show(&mut self, frame: Frame, doing: Option<Working>) {
        self.recorder.observe(&frame);
        self.live.turn.push(&frame);
        let shown = self
            .live
            .status
            .lock()
            .observe(&frame, doing, Instant::now());
        self.live.tell(shown);
    }

    /// The answer these frames belong to.
    pub fn turn(&self) -> &LiveTurn {
        &self.live.turn
    }

    /// The line under the answer, to keep current while the run works.
    pub(super) fn live(&self) -> Arc<Live> {
        self.live.clone()
    }
}

/// An answer's tape with the line under it.
pub(super) struct Live {
    app: Arc<AppState>,
    turn: Arc<LiveTurn>,
    status: Mutex<TurnStatus>,
}

impl Live {
    fn tell(&self, shown: Shown) {
        if let Some(frame) = shown.frame {
            self.turn.push(&frame);
        }
        if let Some(step) = shown.step {
            events::status_changed(&self.app, self.turn.conversation, step);
        }
    }

    /// Wait for `run`, showing meanwhile what a gap held back.
    pub(super) async fn kept_current<T>(&self, run: impl Future<Output = T>) -> T {
        let mut run = Box::pin(run);
        let mut beat = interval(BEAT);
        beat.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                biased;
                end = &mut run => return end,
                _ = beat.tick() => {
                    let shown = self.status.lock().tick(Instant::now());
                    self.tell(shown);
                }
            }
        }
    }
}
