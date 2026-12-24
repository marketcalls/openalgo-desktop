//! How one socket session ends: what the feed makes of a close, the close
//! frame read after a failed write, and the farewell before a deliberate
//! close.

use super::super::stats::DropCause;
use super::{SessionEnd, Supervisor, CLOSED_UNHEARD};
use crate::brokers::common::streaming::{Ended, Message, Reconnect, StopKind};
use futures_util::{SinkExt, StreamExt};
use std::time::Duration;
use tokio_tungstenite::tungstenite::Error as WsError;

/// How long a session whose write failed reads on for the broker's close
/// frame.
const CLOSE_AFTER_WRITE: Duration = Duration::from_millis(500);

/// Longest the feed's farewell frames may take before a deliberate close.
const FAREWELL_WAIT: Duration = Duration::from_secs(1);

impl Supervisor {
    /// How the session ends once the feed has judged how its socket ended
    /// (audit P-12): `cause` when it asks for the usual backoff.
    pub(super) fn judged(&mut self, cause: DropCause, ended: Ended<'_>) -> SessionEnd {
        match self.feed.on_ended(ended) {
            Reconnect::Backoff => SessionEnd::Dropped(cause),
            Reconnect::After(wait) => SessionEnd::DroppedFor(cause, wait),
            Reconnect::Stop {
                kind: StopKind::Auth,
                message,
            } => SessionEnd::AuthFailed(message),
            Reconnect::Stop { kind, message } => SessionEnd::Halted(kind, message),
        }
    }

    /// The broker's close frame after a failed write, read for a moment,
    /// judged by the feed; none heard is a close with no code.
    pub(super) async fn close_after_write<R>(&mut self, read: &mut R) -> SessionEnd
    where
        R: futures_util::Stream<Item = std::result::Result<Message, WsError>> + Unpin,
    {
        let heard = tokio::time::timeout(CLOSE_AFTER_WRITE, async {
            while let Some(Ok(msg)) = read.next().await {
                if let Message::Close(frame) = msg {
                    return frame;
                }
            }
            None
        })
        .await
        .ok()
        .flatten();
        match &heard {
            Some(f) => {
                let ended = Ended::Closed {
                    code: Some(u16::from(f.code)),
                    reason: &f.reason,
                };
                self.judged(DropCause::Closed, ended)
            }
            None => self.judged(DropCause::Closed, CLOSED_UNHEARD),
        }
    }

    /// A deliberate close: the feed's farewell first (Motilal's logout),
    /// bounded, best effort; never after an error or the broker's close.
    pub(super) async fn farewell<S>(&self, write: &mut S)
    where
        S: futures_util::Sink<Message, Error = WsError> + Unpin,
    {
        let frames = self.feed.farewell_frames();
        if frames.is_empty() {
            return;
        }
        let send = async {
            for f in frames {
                write.send(f).await?;
            }
            Ok::<(), WsError>(())
        };
        let _ = tokio::time::timeout(FAREWELL_WAIT, send).await;
    }
}
