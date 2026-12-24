//! The previous closes of the symbols streamed at Quote. No channel of the
//! price socket carries one, so they are read from the quotes API, once a day
//! for each symbol (web `NubraWebSocketAdapter._read_previous_closes`).

use super::super::market_data_v2::{previous_close, read_items, Instrument};
use super::super::Api;
use crate::brokers::common::redact::redact;
use crate::brokers::types::{AuthToken, QuoteKey};
use crate::error::{AppError, Result};
use std::future::Future;
use std::pin::Pin;
use std::task::{ready, Context, Poll};
use std::time::Duration;
use tokio::time::Sleep;
use tokio_util::task::AbortOnDropHandle;

/// Wait after a read that failed; a new subscription ends it. The web has no
/// such wait: it reads again with the next subscription or the next day. After
/// a refused session a new subscription alone starts another read here.
const RETRY: Duration = Duration::from_secs(60);

/// What a read answered: each symbol's close, `None` for one that has none.
pub(super) type Answer = Vec<(QuoteKey, Option<f64>)>;

/// The one read at a time. Its task ends with the feed.
#[derive(Default)]
pub(super) enum Closes {
    /// No symbol's close is to be read.
    #[default]
    Settled,
    /// Some symbol's close is to be read.
    Wanted,
    Reading(AbortOnDropHandle<Result<Answer>>),
    /// The last read failed.
    Waiting(Pin<Box<Sleep>>),
    /// Nubra refused the session at the last read.
    Refused,
}

impl Closes {
    /// A symbol was subscribed whose close is to be read, now or once the read
    /// under way is over. It ends the wait after a read that failed.
    pub(super) fn subscribed(&mut self) {
        if !matches!(self, Closes::Reading(_)) {
            *self = Closes::Wanted;
        }
    }

    /// A price was heard of a symbol whose close is to be read. That is so
    /// from the start of a day until its close is read, and so for every price
    /// after a read that failed: it starts a read only when none is due yet,
    /// or prices would send the failed one again as fast as Nubra answers it.
    pub(super) fn heard(&mut self) {
        if matches!(self, Closes::Settled) {
            *self = Closes::Wanted;
        }
    }

    /// The end of the read under way, `None` for one that failed. `due` names
    /// the symbols to read next; it is asked once per read.
    pub(super) fn poll(
        &mut self,
        cx: &mut Context<'_>,
        api: &Api,
        auth: &AuthToken,
        mut due: impl FnMut() -> Vec<Instrument>,
    ) -> Poll<Option<Answer>> {
        loop {
            match self {
                Closes::Settled | Closes::Refused => return Poll::Pending,
                Closes::Wanted => {
                    let due = due();
                    *self = if due.is_empty() {
                        Closes::Settled
                    } else {
                        let read = read(api.clone(), auth.clone(), due);
                        Closes::Reading(AbortOnDropHandle::new(tokio::spawn(read)))
                    };
                }
                Closes::Waiting(until) => {
                    ready!(until.as_mut().poll(cx));
                    *self = Closes::Wanted;
                }
                Closes::Reading(read) => {
                    let error = match ready!(Pin::new(read).poll(cx)) {
                        Ok(Ok(answer)) => {
                            // A symbol may have come while this read ran.
                            *self = Closes::Wanted;
                            return Poll::Ready(Some(answer));
                        }
                        Ok(Err(e)) => redact(e),
                        Err(e) => AppError::Internal(e.to_string()),
                    };
                    tracing::warn!("Nubra's previous closes could not be read: {}", error);
                    *self = if matches!(error, AppError::Auth(_)) {
                        Closes::Refused
                    } else {
                        Closes::Waiting(Box::pin(tokio::time::sleep(RETRY)))
                    };
                    return Poll::Ready(None);
                }
            }
        }
    }
}

async fn read(api: Api, auth: AuthToken, instruments: Vec<Instrument>) -> Result<Answer> {
    let items = read_items(&api, &auth, &instruments, 1).await?;
    Ok(instruments
        .into_iter()
        .map(|i| {
            let close = items.get(&i.key).and_then(previous_close);
            (i.key, close)
        })
        .collect())
}

#[cfg(test)]
mod tests;
