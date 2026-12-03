//! A master downloaded before the cutoff is downloaded again at the cutoff
//! while its session lives (web openalgo#2533, b6217a0d8
//! `schedule_cutoff_refresh`).
//!
//! A trader who signs in at 07:30 gets the list as it stood before 08:00
//! IST, and a desktop session then lives all day with no further sign-in,
//! so without this it trades the whole day on that list. The web waits in a
//! thread per broker; the desktop checks from the 30 s session poll
//! (`session::poll_tick`), which looks at every slot since its last look
//! (`clock::ist_slots_between`, ARCH-03), so a laptop that slept across
//! 08:00 refreshes when it wakes, as a sign-in would. No start-up
//! scheduling is needed: any session live when 08:00 passes is polled.
//!
//! The cutoff is fixed at 08:00 IST (`super::cutoff`): the web's
//! `MASTER_CONTRACT_CUTOFF_TIME` setting has no desktop equivalent, so
//! `test_the_cutoff_follows_its_setting` is not ported. A crypto session
//! has no daily boundary and its master follows the UTC day
//! (`session::refresh_master_if_day_turned`), so it is never refreshed
//! here.

use super::{claim_and_reset, cutoff, run_claimed, should_download, zone_label};
use crate::brokers::catalog;
use crate::state::AppState;
use chrono::{DateTime, NaiveTime, TimeZone, Utc};
use std::sync::Arc;

/// Polls a refresh waits out a running download before it gives up: about
/// 15 minutes at 30 s apart, as the web's 15 attempts 60 s apart.
pub(crate) const CUTOFF_BUSY_TRIES: u32 = 30;

/// The cutoff at which a master downloaded at `last_download` is due again,
/// or `None` (web `cutoff_refresh_due_at`): due when the last download was
/// today, before the cutoff, and the cutoff has not passed yet. Read in the
/// broker's reference zone, as the smart rule reads it.
pub(crate) fn due_at(
    broker: &str,
    last_download: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> Option<DateTime<Utc>> {
    let last = last_download?;
    let (hour, minute, tz) = cutoff(broker);
    let today = now.with_timezone(&tz).date_naive();
    let cutoff_at = tz
        .from_local_datetime(&today.and_hms_opt(hour, minute, 0)?)
        .single()?
        .with_timezone(&Utc);
    let downloaded_today = last.with_timezone(&tz).date_naive() == today;
    (downloaded_today && last < cutoff_at && now < cutoff_at).then_some(cutoff_at)
}

/// `08:00 IST`, for the log.
pub(crate) fn cutoff_label(broker: &str, at: DateTime<Utc>) -> String {
    let tz = cutoff(broker).2;
    format!(
        "{} {}",
        at.with_timezone(&tz).format("%H:%M"),
        zone_label(tz)
    )
}

/// What one refresh attempt did (web `run_cutoff_refresh`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CutoffOutcome {
    /// The download runs as a task of the session.
    Started,
    /// A sign-in downloaded it after the cutoff already.
    Fresh,
    /// The broker is signed out, or another broker's session runs now.
    NotLoggedIn,
    /// A download for the broker is running; try again at the next poll.
    Busy,
    /// Whether it is due could not be read; try again at the next poll.
    Unreadable,
}

/// Download `broker`'s master again if its session is still the live one
/// and the master is still from before the cutoff.
pub(crate) fn run(ctx: &AppState, broker: &str) -> CutoffOutcome {
    let Some(session) = ctx.get_broker_session().filter(|s| s.broker_id == broker) else {
        tracing::info!(
            "Master contract refresh at the cutoff skipped: {} is not logged in",
            broker
        );
        return CutoffOutcome::NotLoggedIn;
    };
    let reason = match should_download(ctx, broker) {
        Ok((true, reason)) => reason,
        Ok((false, reason)) => {
            tracing::info!(
                "Master contract refresh at the cutoff not needed for {}: {}",
                broker,
                reason
            );
            return CutoffOutcome::Fresh;
        }
        Err(e) => {
            tracing::warn!(
                "Master contract refresh at the cutoff for {}: its last download could not be read: {}",
                broker,
                e
            );
            return CutoffOutcome::Unreadable;
        }
    };
    let (Some(adapter), Some(me)) = (ctx.brokers.get(broker), ctx.arc()) else {
        return CutoffOutcome::NotLoggedIn;
    };
    let Some(claim) = claim_and_reset(&me, broker) else {
        return CutoffOutcome::Busy;
    };
    tracing::info!(
        "Master contract refresh at the cutoff started for {}: {}",
        broker,
        reason
    );
    let auth = session.auth();
    // Weak: the context owns this task, so a strong reference would be a
    // cycle. Aborted with the session; the claim is released either way.
    let weak = Arc::downgrade(&me);
    drop(me);
    ctx.runtime.spawn_task(async move {
        let Some(ctx) = weak.upgrade() else {
            return;
        };
        if run_claimed(&ctx, &adapter, &auth, claim).await.is_ok() {
            ctx.bridge.resync();
        }
    });
    CutoffOutcome::Started
}

/// A refresh at the cutoff that found a download running and tries again
/// at the next poll. One at a time: one session runs at a time, and its
/// teardown drops it (`BrokerRuntime::teardown_locked`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingCutoff {
    broker: String,
    cutoff: DateTime<Utc>,
    busy_tries: u32,
}

/// One session poll that ticked at `last_check` and ticks now: refresh when
/// the live session's cutoff fell in between, or retry a refresh still
/// waiting out a download.
pub(crate) fn poll(ctx: &AppState, last_check: DateTime<Utc>, now: DateTime<Utc>) {
    // Held for the whole poll, so a teardown meanwhile cannot have its
    // clear undone by a retry put back after it.
    let mut slot = ctx.runtime.cutoff.lock();
    let Some(mut pending) = slot.take().or_else(|| crossed(ctx, last_check, now)) else {
        return;
    };
    match run(ctx, &pending.broker) {
        outcome @ (CutoffOutcome::Busy | CutoffOutcome::Unreadable) => {
            pending.busy_tries += 1;
            if pending.busy_tries < CUTOFF_BUSY_TRIES {
                *slot = Some(pending);
            } else {
                let why = if outcome == CutoffOutcome::Busy {
                    "a download kept running"
                } else {
                    "its last download could not be read"
                };
                tracing::warn!(
                    "Master contract refresh at the {} cutoff for {} gave up: {}. The next sign-in downloads it.",
                    cutoff_label(&pending.broker, pending.cutoff),
                    pending.broker,
                    why
                );
            }
        }
        CutoffOutcome::Started | CutoffOutcome::Fresh | CutoffOutcome::NotLoggedIn => {}
    }
}

/// The live session's cutoff, when it fell in `(last_check, now]`.
fn crossed(ctx: &AppState, last_check: DateTime<Utc>, now: DateTime<Utc>) -> Option<PendingCutoff> {
    let broker = ctx.get_broker_session()?.broker_id;
    if !catalog::has_daily_boundary(&broker) {
        return None;
    }
    let (hour, minute, _) = cutoff(&broker);
    let at = NaiveTime::from_hms_opt(hour, minute, 0)?;
    let (_, cutoff) = crate::clock::ist_slots_between(last_check, now, at, |_| true).pop()?;
    Some(PendingCutoff {
        broker,
        cutoff,
        busy_tries: 0,
    })
}

#[cfg(test)]
pub(super) mod tests;
