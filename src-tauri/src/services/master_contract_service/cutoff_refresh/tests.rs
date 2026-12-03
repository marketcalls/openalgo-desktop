//! Web test/test_master_contract_cutoff_refresh.py (openalgo#2533): a
//! master downloaded before the 08:00 IST cutoff is downloaded again at the
//! cutoff while the session lives. The web's waiter thread is the session
//! poll here, so its waiter tests drive `poll` with the poll's own times.

use super::*;
use crate::brokers::common::symbols::tests::row;
use crate::brokers::mock::{MockBroker, MockCall};
use crate::brokers::types::AuthToken;
use crate::brokers::{Broker, BrokerRegistry};
use crate::security::Secret;
use crate::services::master_contract_service::{claim_and_reset, download, DownloadClaim};
use crate::state::testing::{build, TestCtx};
use crate::state::BrokerSession;

pub(crate) fn ist(day: u32, hour: u32, minute: u32, second: u32) -> DateTime<Utc> {
    chrono_tz::Asia::Kolkata
        .with_ymd_and_hms(2026, 12, day, hour, minute, second)
        .unwrap()
        .with_timezone(&Utc)
}

fn utc(day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, hour, minute, 0)
        .unwrap()
}

/// Web test_a_download_before_the_cutoff_is_due_at_the_cutoff
#[test]
fn a_download_before_the_cutoff_is_due_at_the_cutoff() {
    assert_eq!(
        due_at("kotak", Some(ist(1, 7, 46, 0)), ist(1, 7, 50, 0)),
        Some(ist(1, 8, 0, 0))
    );
    assert_eq!(cutoff_label("kotak", ist(1, 8, 0, 0)), "08:00 IST");
}

/// Web test_no_refresh_is_due_otherwise
#[test]
fn no_refresh_is_due_otherwise() {
    for (downloaded, now, why) in [
        (
            Some(ist(1, 8, 28, 0)),
            ist(1, 8, 30, 0),
            "downloaded after the cutoff",
        ),
        (
            Some(ist(1, 7, 46, 0)),
            ist(1, 8, 0, 0),
            "the cutoff has passed",
        ),
        (
            Some(ist(1, 7, 46, 0)),
            ist(1, 10, 35, 0),
            "the cutoff has passed",
        ),
        (
            Some(ist(1, 7, 46, 0) - chrono::Duration::days(1)),
            ist(1, 7, 50, 0),
            "an earlier day",
        ),
        (None, ist(1, 7, 50, 0), "never downloaded"),
    ] {
        assert_eq!(due_at("kotak", downloaded, now), None, "{}", why);
    }
}

/// Web test_a_crypto_broker_is_never_due: its cutoff is 00:00 UTC, so
/// every download of the UTC day is after it.
#[test]
fn a_crypto_broker_is_never_due() {
    assert_eq!(
        due_at("deltaexchange", Some(utc(1, 0, 5)), utc(1, 1, 0)),
        None
    );
}

/// A Kotak session whose master was downloaded at 07:46 IST on 1 December
/// (also the kept-cache tests' world).
pub(crate) struct World {
    pub(crate) t: TestCtx,
    pub(crate) kotak: Arc<MockBroker>,
}

impl World {
    async fn new() -> Self {
        Self::of("kotak", ist(1, 7, 46, 0)).await
    }

    /// `id`'s session, its master downloaded at `downloaded`.
    pub(crate) async fn of(id: &'static str, downloaded: DateTime<Utc>) -> Self {
        let kotak = Arc::new(MockBroker::new(id));
        *kotak.master.lock() = Some(Ok(vec![row("SBIN", "SBIN-EQ", "NSE", "3045")]));
        let t = build(
            BrokerRegistry::with(vec![kotak.clone() as Arc<dyn Broker>]),
            downloaded,
        );
        let w = Self { t, kotak };
        w.sign_in(id);
        let adapter: Arc<dyn Broker> = w.kotak.clone();
        download(&w.t.ctx, &adapter, &AuthToken::new("t"))
            .await
            .unwrap();
        w
    }

    fn sign_in(&self, broker: &str) {
        self.t.ctx.set_broker_session(Some(BrokerSession {
            broker_id: broker.into(),
            auth_token: Secret::new("t"),
            feed_token: None,
            user_id: "U1".into(),
            user_name: None,
            authenticated_at: self.t.ctx.now(),
        }));
    }

    pub(crate) fn downloads(&self) -> usize {
        self.kotak
            .calls()
            .iter()
            .filter(|c| **c == MockCall::MasterContract)
            .count()
    }

    /// Hold the download claim, as a running download does.
    pub(crate) fn hold_claim(&self) -> DownloadClaim {
        claim_and_reset(&self.t.ctx, self.kotak.id()).unwrap()
    }

    fn pending(&self) -> Option<PendingCutoff> {
        self.t.ctx.runtime.cutoff.lock().clone()
    }

    /// One session poll from `from` to `to`, the clock at `to`.
    fn poll(&self, from: DateTime<Utc>, to: DateTime<Utc>) {
        self.t.clock.set(to);
        poll(&self.t.ctx, from, to);
    }

    /// Wait for a started refresh to finish: `n` downloads, none running.
    async fn settled(&self, n: usize) {
        for _ in 0..500 {
            if self.downloads() == n && !self.t.ctx.runtime.claims.is_running(self.kotak.id()) {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("{} downloads, want {}", self.downloads(), n);
    }

    /// The last download time the status row records.
    fn last_download(&self) -> Option<DateTime<Utc>> {
        let conn = self.t.ctx.sqlite.conn().unwrap();
        crate::db::sqlite::master_contract_status::last_download_time(&conn, self.kotak.id())
            .unwrap()
    }
}

/// Web test_the_refresh_downloads_a_stale_contract
#[tokio::test]
async fn the_refresh_downloads_a_stale_contract() {
    let w = World::new().await;
    w.t.clock.set(ist(1, 8, 0, 15));
    assert_eq!(run(&w.t.ctx, "kotak"), CutoffOutcome::Started);
    w.settled(2).await;
    assert_eq!(w.last_download(), Some(ist(1, 8, 0, 15)));
}

/// Web test_the_refresh_leaves_a_contract_a_login_refreshed
#[tokio::test]
async fn the_refresh_leaves_a_contract_a_login_refreshed() {
    let w = World::new().await;
    w.t.clock.set(ist(1, 8, 0, 10));
    let adapter: Arc<dyn Broker> = w.kotak.clone();
    download(&w.t.ctx, &adapter, &AuthToken::new("t"))
        .await
        .unwrap();
    assert_eq!(run(&w.t.ctx, "kotak"), CutoffOutcome::Fresh);
    assert_eq!(w.downloads(), 2);
}

/// Web test_the_refresh_needs_the_broker_still_logged_in
#[tokio::test]
async fn the_refresh_needs_the_broker_still_logged_in() {
    let w = World::new().await;
    w.t.clock.set(ist(1, 8, 0, 15));
    w.t.ctx.set_broker_session(None);
    assert_eq!(run(&w.t.ctx, "kotak"), CutoffOutcome::NotLoggedIn);
    w.sign_in("zerodha");
    assert_eq!(run(&w.t.ctx, "kotak"), CutoffOutcome::NotLoggedIn);
    assert_eq!(w.downloads(), 1);
}

/// Web test_the_refresh_reports_a_running_download
#[tokio::test]
async fn the_refresh_reports_a_running_download() {
    let w = World::new().await;
    w.t.clock.set(ist(1, 8, 0, 15));
    let _running = w.hold_claim();
    assert_eq!(run(&w.t.ctx, "kotak"), CutoffOutcome::Busy);
    assert_eq!(w.downloads(), 1);
}

/// Web test_a_finished_download_schedules_the_refresh and
/// test_the_waiter_refreshes_at_the_cutoff_and_clears_its_entry: the poll
/// that crosses 08:00 downloads once, and the next one does nothing.
#[tokio::test]
async fn the_poll_across_the_cutoff_refreshes_once() {
    let w = World::new().await;
    w.poll(ist(1, 7, 59, 15), ist(1, 7, 59, 45));
    assert_eq!(w.downloads(), 1, "before the cutoff");
    w.poll(ist(1, 7, 59, 45), ist(1, 8, 0, 15));
    w.settled(2).await;
    assert_eq!(w.pending(), None);
    w.poll(ist(1, 8, 0, 15), ist(1, 8, 0, 45));
    assert_eq!(w.downloads(), 2, "the next poll does nothing");
}

/// Desktop: the session poll (`session::poll_tick`) is what runs it.
#[tokio::test]
async fn the_session_poll_refreshes_at_the_cutoff() {
    let w = World::new().await;
    w.t.clock.set(ist(1, 8, 0, 15));
    crate::session::poll_tick(&w.t.ctx, ist(1, 7, 59, 45)).await;
    w.settled(2).await;
    assert_eq!(w.last_download(), Some(ist(1, 8, 0, 15)));
}

/// Web test_one_waiting_refresh_per_broker_and_cutoff and the waiter's
/// retry: a running download is waited out by one entry, then refreshed.
#[tokio::test]
async fn a_running_download_is_waited_out_by_one_entry() {
    let w = World::new().await;
    let running = w.hold_claim();
    w.poll(ist(1, 7, 59, 45), ist(1, 8, 0, 15));
    w.poll(ist(1, 8, 0, 15), ist(1, 8, 0, 45));
    let entry = w.pending().unwrap();
    assert_eq!(entry.broker, "kotak");
    assert_eq!(entry.cutoff, ist(1, 8, 0, 0));
    assert_eq!(entry.busy_tries, 2);
    drop(running);
    w.poll(ist(1, 8, 0, 45), ist(1, 8, 1, 15));
    w.settled(2).await;
    assert_eq!(w.pending(), None);
}

/// Web test_the_waiter_gives_up_on_a_download_that_never_ends
#[tokio::test]
async fn the_poll_gives_up_on_a_download_that_never_ends() {
    let w = World::new().await;
    let _running = w.hold_claim();
    let mut at = ist(1, 7, 59, 45);
    for _ in 0..CUTOFF_BUSY_TRIES {
        assert_eq!(w.downloads(), 1);
        let next = at + chrono::Duration::seconds(30);
        w.poll(at, next);
        at = next;
    }
    assert_eq!(w.pending(), None);
    w.poll(at, at + chrono::Duration::seconds(30));
    assert_eq!(w.pending(), None, "no new entry after giving up");
    assert_eq!(w.downloads(), 1);
}

/// Web test_the_waiter_keeps_a_newer_entry: on the desktop one session
/// runs at a time and its teardown drops the waiting refresh, so a new
/// session never inherits it.
#[tokio::test]
async fn the_session_teardown_drops_a_waiting_refresh() {
    let w = World::new().await;
    let _running = w.hold_claim();
    w.poll(ist(1, 7, 59, 45), ist(1, 8, 0, 15));
    assert!(w.pending().is_some());
    w.t.ctx.runtime.teardown(&w.t.ctx).await;
    assert_eq!(w.pending(), None);
}

/// Web test_nothing_is_scheduled_when_no_refresh_is_due: a master a
/// sign-in downloaded after the cutoff is left alone, and a poll that
/// crosses no cutoff does nothing.
#[tokio::test]
async fn nothing_is_refreshed_when_none_is_due() {
    let w = World::of("kotak", ist(1, 8, 0, 5)).await;
    w.poll(ist(1, 7, 59, 45), ist(1, 8, 0, 15));
    w.poll(ist(1, 8, 28, 0), ist(1, 8, 28, 30));
    assert_eq!(w.pending(), None);
    assert_eq!(w.downloads(), 1);
}

/// Desktop: a computer that slept across 08:00 refreshes when it wakes.
#[tokio::test]
async fn a_session_that_slept_across_the_cutoff_refreshes_on_waking() {
    let w = World::new().await;
    w.poll(ist(1, 7, 50, 0), ist(1, 9, 30, 0));
    w.settled(2).await;
    assert_eq!(w.last_download(), Some(ist(1, 9, 30, 0)));
}

/// Desktop: a crypto session follows the UTC day, never the IST cutoff.
#[tokio::test]
async fn a_crypto_session_is_never_refreshed_at_the_cutoff() {
    let w = World::of("deltaexchange", ist(1, 7, 46, 0)).await;
    w.poll(ist(1, 7, 59, 45), ist(1, 8, 0, 15));
    assert_eq!(w.pending(), None);
    assert_eq!(w.downloads(), 1);
}
