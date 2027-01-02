//! The waiting line and the clock (the web's `test/test_agent_run_queue.py`).
//! What an answer started here is and may do is tested through the routes,
//! in `agent/chat/tests/unattended.rs`.

use super::clock::{look, LOOK_EVERY};
use super::line::{
    Job, Key, Lane, Line, Slot, Work, CHAT_NOT_FREE, DUE_AT_ONCE, MAX_AI_TURNS, MAX_WAIT,
    PASSED_BY, START_SPACING, TRY_AGAIN, WAITED_TOO_LONG,
};
use super::Source;
use crate::agent::tools::testkit::friday_morning;
use crate::brokers::BrokerRegistry;
use crate::error::{AppError, Result};
use crate::state::testing::{build, TestCtx};
use crate::state::AppState;
use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use futures_util::FutureExt;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::sync::Notify;

/// What became of the work a test offers, and the slots it holds.
#[derive(Default)]
struct Book {
    started: Mutex<Vec<i64>>,
    skipped: Mutex<Vec<(i64, DateTime<Utc>, String)>>,
    slots: Mutex<Vec<Slot>>,
    /// Starts are refused: the work is not wanted any more, say, or its chat
    /// answers.
    refuses: AtomicBool,
    /// How many starts were tried.
    tries: AtomicUsize,
}

struct Noted {
    row: i64,
    book: Arc<Book>,
}

#[async_trait]
impl Job for Noted {
    async fn start(&self, _: &Arc<AppState>, slot: Slot) -> bool {
        self.book.tries.fetch_add(1, Ordering::SeqCst);
        if self.book.refuses.load(Ordering::SeqCst) {
            return false;
        }
        self.book.started.lock().push(self.row);
        self.book.slots.lock().push(slot);
        true
    }

    async fn skip(&self, _: &Arc<AppState>, due: DateTime<Utc>, why: &str) {
        self.book.skipped.lock().push((self.row, due, why.into()));
    }
}

const WORK: &str = "work";

fn key(row: i64) -> Key {
    Key { source: WORK, row }
}

struct Bench {
    t: TestCtx,
    bell: Arc<Notify>,
    line: Line,
    book: Arc<Book>,
}

fn bench() -> Bench {
    let bell = Arc::new(Notify::new());
    Bench {
        t: build(BrokerRegistry::new(), friday_morning()),
        line: Line::new(bell.clone()),
        bell,
        book: Arc::default(),
    }
}

impl Bench {
    fn work(&self, row: i64, due: DateTime<Utc>) -> Work {
        Work {
            key: key(row),
            lane: Lane::Ai,
            due,
            held: false,
            newer_due_replaces: false,
            job: Arc::new(Noted {
                row,
                book: self.book.clone(),
            }),
        }
    }

    /// Offer what of `rows` has not started or been skipped.
    async fn offer(&self, rows: impl IntoIterator<Item = i64>, now: DateTime<Utc>) {
        let gone = |row: &i64| {
            self.book.started.lock().contains(row)
                || self.book.skipped.lock().iter().any(|(r, ..)| r == row)
        };
        let due = rows
            .into_iter()
            .filter(|row| !gone(row))
            .map(|row| self.work(row, ten()))
            .collect();
        self.line.offer(&self.t.ctx, due, &[], now).await;
    }

    fn started(&self) -> Vec<i64> {
        self.book.started.lock().clone()
    }

    fn rang(&self) -> bool {
        self.bell.notified().now_or_never().is_some()
    }
}

fn ten() -> DateTime<Utc> {
    friday_morning()
}

fn after(seconds: i64) -> DateTime<Utc> {
    ten() + Duration::seconds(seconds)
}

/// Twenty times at once: two answer at a time, starts stay apart, and the
/// earliest due goes first whatever order they were offered in.
#[tokio::test]
async fn twenty_due_at_once_start_two_at_a_time_in_their_order() {
    let b = bench();
    let due: Vec<Work> = (1..=20)
        .rev()
        .map(|row| b.work(row, ten() - Duration::seconds(60 - row)))
        .collect();
    let mut at = 0;
    let mut starts = Vec::new();
    while b.started().len() < 20 {
        let left = due
            .iter()
            .filter(|w| !b.started().contains(&w.key.row))
            .cloned()
            .collect();
        let before = b.started().len();
        b.line.offer(&b.t.ctx, left, &[], after(at)).await;
        if b.started().len() > before {
            assert_eq!(b.started().len(), before + 1, "one start at a time");
            starts.push(at);
        }
        assert!(b.book.slots.lock().len() <= MAX_AI_TURNS);
        // Each answers for nine seconds.
        if at % 9 == 8 {
            b.book.slots.lock().clear();
        }
        at += 1;
        assert!(at < 600, "only {:?} started", b.started());
    }
    assert_eq!(b.started(), (1..=20).collect::<Vec<_>>());
    let apart = starts.windows(2).map(|w| w[1] - w[0]).min().unwrap();
    assert!(apart >= START_SPACING.as_secs() as i64, "{:?}", starts);
    assert!(b.book.skipped.lock().is_empty());
}

/// What waits only for the spacing is looked at again when that is over,
/// and a clock that was set back holds nothing up.
#[tokio::test]
async fn two_starts_are_apart_and_the_clock_looks_again_in_time() {
    let b = bench();
    b.offer([1, 2], ten()).await;
    assert_eq!(b.started(), [1]);
    let sleeps = |now| b.line.next_look(now, LOOK_EVERY);
    assert_eq!(sleeps(after(1)), std::time::Duration::from_secs(2));
    b.offer([1, 2], after(2)).await;
    assert_eq!(b.started(), [1]);
    b.offer([1, 2], after(-3600)).await;
    assert_eq!(b.started(), [1, 2], "set back an hour");
    assert_eq!(sleeps(after(-3600)), LOOK_EVERY, "nothing waits");
    b.offer([3], after(0)).await;
    assert_eq!(sleeps(after(0)), LOOK_EVERY, "a slot has to come free");
}

/// It never starts late: an answer about 10:00 that comes at 10:10 misleads.
#[tokio::test]
async fn what_waited_ten_minutes_is_skipped_and_says_so_once() {
    let b = bench();
    b.offer([1], ten()).await;
    b.offer([2], after(3)).await;
    assert_eq!(b.started(), [1, 2]);
    let first = after(6);
    b.offer([3], first).await;
    assert_eq!(b.line.ahead_of(key(3)), Some(0));
    let wait = Duration::from_std(MAX_WAIT).unwrap();
    b.offer([3], first + wait - Duration::seconds(1)).await;
    assert!(b.book.skipped.lock().is_empty());
    b.book.slots.lock().clear();
    b.offer([3], first + wait).await;
    b.offer([3], first + wait + Duration::seconds(20)).await;
    assert_eq!(
        *b.book.skipped.lock(),
        [(3, ten(), WAITED_TOO_LONG.to_string())]
    );
    assert_eq!(b.started(), [1, 2]);
    assert_eq!(b.line.ahead_of(key(3)), None);
}

/// A routine's 10:00 that still waits when its 10:05 comes is skipped for
/// that one; a check-back has one time, and a new one is another wait.
#[tokio::test]
async fn a_newer_time_takes_the_place_of_the_one_that_waits() {
    for replaces in [true, false] {
        let b = bench();
        let _held = [
            b.line.claim(Lane::Ai, ten()).unwrap(),
            b.line.claim(Lane::Ai, ten()).unwrap(),
        ];
        let work = |due| Work {
            newer_due_replaces: replaces,
            ..b.work(1, due)
        };
        let offer = |w, now| b.line.offer(&b.t.ctx, vec![w], &[], now);
        offer(work(ten()), ten()).await;
        offer(work(after(300)), after(300)).await;
        let told = [(1, ten(), PASSED_BY.to_string())];
        assert_eq!(*b.book.skipped.lock(), told[..usize::from(replaces)]);
        // Its ten minutes begin with the new time.
        offer(work(after(300)), after(800)).await;
        assert_eq!(b.book.skipped.lock().len(), usize::from(replaces));
        offer(work(after(300)), after(900)).await;
        assert_eq!(b.book.skipped.lock().last().unwrap().1, after(300));
        assert!(b.started().is_empty());
    }
}

/// Its chat answers: the next one goes ahead, and it is skipped like any
/// other when its time is over.
#[tokio::test]
async fn work_that_is_held_keeps_its_place_and_lets_the_next_one_by() {
    let b = bench();
    let held = Work {
        held: true,
        ..b.work(1, ten())
    };
    let offer = |now| {
        let due = vec![held.clone(), b.work(2, after(1))];
        b.line.offer(&b.t.ctx, due, &[], now)
    };
    offer(after(1)).await;
    assert_eq!(b.started(), [2]);
    assert_eq!(b.line.ahead_of(key(1)), Some(0));
    let due = vec![held.clone()];
    b.line.offer(&b.t.ctx, due, &[], after(601)).await;
    assert_eq!(
        *b.book.skipped.lock(),
        [(1, ten(), CHAT_NOT_FREE.to_string())]
    );
}

/// The system page counts what answers and what waits for its turn (the web's
/// `test_the_system_report_counts_background_runs_by_kind`); work that waits
/// for its own chat is not in that line.
#[tokio::test]
async fn the_system_page_counts_the_runs_that_work_and_wait() {
    let b = bench();
    let app = &b.t.ctx;
    let line = app.agent.unattended().line();
    let held = Work {
        held: true,
        ..b.work(1, ten())
    };
    let due = vec![held, b.work(2, ten()), b.work(3, ten()), b.work(4, ten())];
    line.offer(app, due, &[], ten()).await;
    assert_eq!(b.started(), [2]);
    let shown = || {
        let payload = crate::services::system_info::system_payload(app, None, true);
        let report = crate::services::system_info::render_report(app, &payload, false).unwrap();
        (payload["runtime"]["agent_background_runs"].clone(), report)
    };
    let (runs, report) = shown();
    assert_eq!(
        runs,
        serde_json::json!({
            "running": {"ai": 1, "code": 0},
            "queued": {"ai": 2, "code": 0},
            "caps": {"ai": 2, "code": 2}
        })
    );
    assert!(report.contains("Agent background runs: 1 working, 2 waiting"));
    b.book.slots.lock().clear();
    line.forget();
    assert!(shown()
        .1
        .contains("Agent background runs: 0 working, 0 waiting"));
}

/// A script waits behind no answer, no answer behind a script, and two of
/// them start in one second.
#[tokio::test]
async fn a_script_has_places_of_its_own() {
    let b = bench();
    let script = |row, due| Work {
        lane: Lane::Script,
        ..b.work(row, due)
    };
    let offer = |due, now| b.line.offer(&b.t.ctx, due, &[], now);
    let answers = [
        b.line.claim(Lane::Ai, ten()).unwrap(),
        b.line.claim(Lane::Ai, ten()).unwrap(),
    ];
    let due = || {
        vec![
            b.work(1, ten()),
            script(2, ten()),
            script(3, ten()),
            script(4, after(1)),
        ]
    };
    offer(due(), after(1)).await;
    assert_eq!(b.started(), [2, 3]);
    assert_eq!(
        (b.line.ahead_of(key(1)), b.line.ahead_of(key(4))),
        (Some(0), Some(0))
    );
    let counts = |lane| {
        let counts = b.line.counts(lane);
        (counts.working, counts.waiting)
    };
    assert_eq!((counts(Lane::Ai), counts(Lane::Script)), ((2, 1), (2, 1)));
    assert_eq!(
        b.line.claim(Lane::Script, after(1)).unwrap_err(),
        "2 automations are already running their code. Run it again when one finishes."
    );
    drop(answers);
    let left = || vec![b.work(1, ten()), script(4, after(1))];
    offer(left(), after(2)).await;
    assert!(b.started() == [2, 3], "an answer two seconds after another");
    offer(left(), after(4)).await;
    assert_eq!(b.started(), [2, 3, 1]);
    b.book.slots.lock().remove(0);
    offer(vec![script(4, after(1))], after(5)).await;
    assert_eq!(b.started(), [2, 3, 1, 4]);
}

/// "Run now" is the trader's: ahead of the line, and not past the limit.
#[tokio::test]
async fn a_run_the_trader_asks_for_goes_ahead_and_never_past_the_limit() {
    let b = bench();
    let first = b.line.claim(Lane::Ai, ten()).unwrap();
    b.offer([1], after(1)).await;
    assert!(
        b.started().is_empty(),
        "a start the trader asked for counts"
    );
    let second = b.line.claim(Lane::Ai, after(1)).unwrap();
    assert_eq!(
        b.line.claim(Lane::Ai, after(9)).unwrap_err(),
        "2 background runs are already answering. Run it again when one finishes."
    );
    b.offer([1], after(9)).await;
    assert!(b.started().is_empty());
    assert!(!b.rang());
    drop(first);
    assert!(b.rang(), "a place is free for what waits");
    b.offer([1], after(9)).await;
    assert_eq!(b.started(), [1]);
    drop(second);
    assert!(!b.rang(), "nothing waits");
}

/// A table that could not be read takes nobody's place away; one that was
/// read and has the work no more does.
#[tokio::test]
async fn a_source_that_cannot_be_read_keeps_its_place_and_its_wait() {
    let b = bench();
    let held = [
        b.line.claim(Lane::Ai, ten()).unwrap(),
        b.line.claim(Lane::Ai, ten()).unwrap(),
    ];
    b.offer([1, 2], ten()).await;
    assert_eq!(b.line.ahead_of(key(2)), Some(1));
    b.line.offer(&b.t.ctx, vec![], &[WORK], after(300)).await;
    assert_eq!(b.line.ahead_of(key(2)), Some(1));
    b.offer([1], after(301)).await;
    assert_eq!(b.line.ahead_of(key(2)), None, "cancelled meanwhile");
    b.offer([1], after(600)).await;
    assert_eq!(b.book.skipped.lock().len(), 1, "it waited all the while");
    drop(held);
}

/// A start that came to nothing gives its slot back and holds up nobody.
#[tokio::test]
async fn a_start_that_came_to_nothing_costs_no_slot_and_no_time() {
    let b = bench();
    b.book.refuses.store(true, Ordering::SeqCst);
    b.offer([1, 2, 3, 4], ten()).await;
    b.book.refuses.store(false, Ordering::SeqCst);
    b.offer([5], ten()).await;
    assert_eq!(b.started(), [5]);
}

/// Its chat answers, or waits for the trader, each time it is tried: it is
/// tried every fifteen seconds and not at every look, its place is given back
/// without waking the clock for it again, and its ten minutes are counted
/// from when it came. An answer about 10:00 never comes at 11:00.
#[tokio::test]
async fn work_whose_chat_stays_busy_is_tried_now_and_then_and_skipped_in_time() {
    let b = bench();
    b.book.refuses.store(true, Ordering::SeqCst);
    let tries = || b.book.tries.load(Ordering::SeqCst);
    let wait = i64::try_from(MAX_WAIT.as_secs()).unwrap();
    let again = i64::try_from(TRY_AGAIN.as_secs()).unwrap();
    for second in 0..wait {
        b.offer([1], after(second)).await;
        assert!(!b.rang(), "at {} s", second);
        assert_eq!(tries() as i64, second / again + 1, "at {} s", second);
    }
    assert!(b.book.skipped.lock().is_empty());
    b.book.refuses.store(false, Ordering::SeqCst);
    b.offer([1], after(wait)).await;
    assert_eq!(
        *b.book.skipped.lock(),
        [(1, ten(), CHAT_NOT_FREE.to_string())]
    );
    assert!(b.started().is_empty());
}

/// One that stays busy keeps its turn and holds up nobody, and starts as soon
/// as it is tried again with its chat free; a clock set back does not put
/// that off.
#[tokio::test]
async fn work_that_was_tried_in_vain_lets_the_others_by_and_starts_later() {
    for set_back in [false, true] {
        let b = bench();
        b.book.refuses.store(true, Ordering::SeqCst);
        b.offer([1], ten()).await;
        b.book.refuses.store(false, Ordering::SeqCst);
        b.offer([1, 2], after(1)).await;
        assert_eq!(b.started(), [2]);
        assert_eq!(b.line.ahead_of(key(1)), Some(0));
        b.book.slots.lock().clear();
        assert!(!b.rang(), "it is looked at in time anyway");
        b.offer([1, 2], after(if set_back { -3600 } else { 15 }))
            .await;
        assert_eq!(b.started(), [2, 1]);
        assert_eq!(b.line.ahead_of(key(1)), None);
    }
}

// ------------------------------------------------------------- the clock

/// A table whose first rows are due until they are claimed.
struct Rows {
    reads: AtomicUsize,
    fails: AtomicBool,
    due: AtomicUsize,
    book: Mutex<Option<Arc<Book>>>,
    /// The looks that are reading it now, and the most there were at once.
    reading: AtomicUsize,
    at_once: AtomicUsize,
}

static ROWS: Rows = Rows {
    reads: AtomicUsize::new(0),
    fails: AtomicBool::new(false),
    due: AtomicUsize::new(0),
    book: Mutex::new(None),
    reading: AtomicUsize::new(0),
    at_once: AtomicUsize::new(0),
};

struct Broken;

#[async_trait]
impl Source for Broken {
    fn name(&self) -> &'static str {
        "broken"
    }
    async fn due(&self, _: &Arc<AppState>, _: &str, _: DateTime<Utc>) -> Result<Vec<Work>> {
        Err(AppError::Internal("no such table".into()))
    }
}

struct Due;

#[async_trait]
impl Source for Due {
    fn name(&self) -> &'static str {
        WORK
    }
    async fn due(&self, _: &Arc<AppState>, user: &str, _: DateTime<Utc>) -> Result<Vec<Work>> {
        assert_eq!(user, "trader");
        ROWS.reads.fetch_add(1, Ordering::SeqCst);
        let reading = ROWS.reading.fetch_add(1, Ordering::SeqCst) + 1;
        ROWS.at_once.fetch_max(reading, Ordering::SeqCst);
        // Long enough for another look to come in, if one could.
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        ROWS.reading.fetch_sub(1, Ordering::SeqCst);
        if ROWS.fails.load(Ordering::SeqCst) {
            return Err(AppError::Internal("locked".into()));
        }
        let book = ROWS.book.lock().clone().unwrap();
        let rows = 1..=ROWS.due.load(Ordering::SeqCst) as i64;
        let left = rows.filter(|row| !book.started.lock().contains(row));
        Ok(left
            .map(|row| Work {
                key: key(row),
                lane: Lane::Ai,
                due: ten(),
                held: false,
                newer_due_replaces: false,
                job: Arc::new(Noted {
                    row,
                    book: book.clone(),
                }),
            })
            .collect())
    }
}

static TEST_SOURCES: &[&dyn Source] = &[&Broken, &Due];

/// The app with [`Due`]'s `rows` due, and a trader signed in or not. The
/// sources are statics, so what reads them runs one at a time.
async fn clocked(rows: usize, signed_in: bool) -> (TestCtx, Arc<Book>, impl Sized) {
    static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let alone = ONE_AT_A_TIME.lock().await;
    let t = build(BrokerRegistry::new(), ten());
    let book: Arc<Book> = Arc::default();
    *ROWS.book.lock() = Some(book.clone());
    ROWS.reads.store(0, Ordering::SeqCst);
    ROWS.fails.store(false, Ordering::SeqCst);
    ROWS.due.store(rows, Ordering::SeqCst);
    // An app that ended while it read it never said so.
    ROWS.reading.store(0, Ordering::SeqCst);
    ROWS.at_once.store(0, Ordering::SeqCst);
    t.ctx.agent.unattended().set_sources(TEST_SOURCES);
    use crate::services::auth_service::AuthService;
    AuthService::setup(&t.ctx, "trader", "t@example.com", "Str0ng!Passw0rd").unwrap();
    if signed_in {
        let s = t.ctx.sessions.create(t.ctx.now());
        t.ctx
            .sessions
            .update(&s.id, |x| x.user = Some("trader".into()));
    }
    (t, book, alone)
}

/// Two looks at the same moment (a tick and a bell) go one after the other,
/// so a row starts once, and a source that cannot be read holds up no other.
#[tokio::test]
async fn two_looks_at_once_start_what_is_due_once() {
    let (t, book, _alone) = clocked(1, true).await;
    tokio::join!(look(&t.ctx), look(&t.ctx));
    assert_eq!(*book.started.lock(), [1]);
    assert!(ROWS.reads.load(Ordering::SeqCst) >= 2);
    assert_eq!(ROWS.at_once.load(Ordering::SeqCst), 1);
}

/// Signed out, or with the keys locked, it does not even ask what is due,
/// and nothing counts as having waited.
#[tokio::test]
async fn nothing_is_looked_for_while_nobody_is_signed_in() {
    let (t, book, _alone) = clocked(3, false).await;
    look(&t.ctx).await;
    assert_eq!(ROWS.reads.load(Ordering::SeqCst), 0);
    let s = t.ctx.sessions.create(t.ctx.now());
    t.ctx
        .sessions
        .update(&s.id, |x| x.user = Some("trader".into()));
    look(&t.ctx).await;
    let line = t.ctx.agent.unattended().line();
    assert_eq!(*book.started.lock(), [1]);
    assert_eq!(line.ahead_of(key(3)), Some(1));
    // Signed in, and the keys have left memory.
    t.ctx.security.lock();
    look(&t.ctx).await;
    let reads = ROWS.reads.load(Ordering::SeqCst);
    look(&t.ctx).await;
    assert_eq!(ROWS.reads.load(Ordering::SeqCst), reads);
    assert_eq!(line.ahead_of(key(3)), None);
}

/// A computer that slept for an hour held nothing up behind other runs.
#[tokio::test]
async fn a_sleep_is_no_wait() {
    let (t, book, _alone) = clocked(2, true).await;
    let clock = t.ctx.agent.unattended();
    look(&t.ctx).await;
    assert_eq!(clock.line().ahead_of(key(2)), Some(0));
    t.clock.advance(Duration::hours(1));
    crate::services::lifecycle::wake::woke(&t.ctx, std::time::Duration::from_secs(3600)).await;
    look(&t.ctx).await;
    assert_eq!(*book.started.lock(), [1, 2]);
    assert!(book.skipped.lock().is_empty());
}

/// The app's own clock looks when it is rung for, and ends with the app.
#[tokio::test]
async fn the_clock_looks_when_it_is_rung_and_ends_with_the_app() {
    let (t, _, _alone) = clocked(0, true).await;
    let reads = || ROWS.reads.load(Ordering::SeqCst);
    for bell in ["the first", "the second"] {
        let before = reads();
        t.ctx.agent.unattended().ring();
        let looked = async {
            while reads() == before {
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            }
        };
        tokio::time::timeout(std::time::Duration::from_secs(10), looked)
            .await
            .expect(bell);
    }
    t.ctx.shutdown().await;
    let before = reads();
    t.ctx.agent.unattended().ring();
    tokio::task::yield_now().await;
    assert_eq!((reads(), t.ctx.task_count()), (before, 0));
}

/// A table with more rows due than it may offer cannot fill the line.
#[tokio::test]
async fn a_source_offers_no_more_than_its_share() {
    let (t, _, _alone) = clocked(DUE_AT_ONCE + 5, true).await;
    look(&t.ctx).await;
    let line = t.ctx.agent.unattended().line();
    let last = DUE_AT_ONCE as i64;
    assert_eq!(line.ahead_of(key(last)), Some(DUE_AT_ONCE - 2));
    assert_eq!(line.ahead_of(key(last + 1)), None);
}
