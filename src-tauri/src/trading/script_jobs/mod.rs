//! Short OpenScript jobs: one script, run once over bars that are there, with
//! one answer. A backtest of the Agent's is one kind, a look at a script's last
//! bars another ([`kind`]).
//!
//! **The engine is the app's one.** A job runs where a live run does, in a page
//! of its own: a hidden window on the desktop, QuickJS in this process on the
//! server build. The page (`src/runner/job.ts`) gets its job, reads bars and
//! answers, through four routes that take the job's own secret
//! (`server::routes::openscript_runner::jobs`). None of them takes an order, and there is
//! no session, no API key and no other route for the page to use: the window has
//! no Tauri IPC (no capability names it), and a script is data the engine walks,
//! with no way to fetch or to open a file.
//!
//! **Live runs come first.** A job has its own host, its own table and its own
//! places ([`Places`]), so it never takes a live run's place and never ends one.
//! On the server its thread also has a lower priority than a live run's.
//!
//! **Everything ends here.** [`ScriptJobs::run`] owns the page: whatever happens,
//! an answer, a stop, the time limit, a sign-out, a page that went quiet, the page
//! is closed and the place given back before it returns or is dropped.

mod bars;
mod kind;

pub use bars::{read as read_bars, Bars, BROKER, HISTORIFY};
pub use kind::{Asked, Bounds, JobKind, Places, Series, Span, Stop};
pub use kind::{MAX_ANSWER_BYTES, MAX_BARS, MAX_OTHER_SERIES, MAX_TIME, MAX_WAIT};

use crate::state::AppState;
use crate::trading::runner::host::{Launch, RunnerHost};
use parking_lot::{Mutex, RwLock};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{oneshot, OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// Jobs in the whole app at once, where each has a window of its own.
pub const WINDOWS_AT_ONCE: usize = 4;
/// And where they run in this process, beside up to five live runs: one of each
/// kind, so that a small server keeps a processor for what trades.
pub const IN_PROCESS_AT_ONCE: usize = 2;

/// How long a page may take to ask for its job.
const FIRST_WORD: Duration = Duration::from_secs(30);
/// How long a page that says it is there (every 3 s, `src/runner/jobMain.ts`)
/// may be quiet. Its process is gone then, or its computer slept.
const SILENCE: Duration = Duration::from_secs(20);
/// How often that is looked at.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// Times one job may ask for bars: each series with its warm-up and without.
const MAX_READS: usize = 2 * (MAX_OTHER_SERIES + 1);

const NO_HOST: &str = "The script could not be run because OpenAlgo is not ready yet. Try again.";
const CLOSING: &str = "The script was not run because OpenAlgo is closing.";

/// A job's answer, or why it has none.
type Answer = Result<Value, Stop>;

/// Where jobs run, and the places of each kind there.
struct Seat {
    host: Arc<dyn RunnerHost>,
    places: [Arc<Semaphore>; Places::ALL.len()],
    each: usize,
}

impl Seat {
    fn new(host: Arc<dyn RunnerHost>, at_once: usize) -> Self {
        let each = (at_once / Places::ALL.len()).max(1);
        Self {
            host,
            places: std::array::from_fn(|_| Arc::new(Semaphore::new(each))),
            each,
        }
    }

    /// A place of this kind, waited for no longer than `wait`.
    async fn place(&self, kind: Places, wait: Duration) -> Result<OwnedSemaphorePermit, Stop> {
        let places = self.places[kind.index()].clone();
        if let Ok(place) = places.clone().try_acquire_owned() {
            return Ok(place);
        }
        match tokio::time::timeout(wait, places.acquire_owned()).await {
            Ok(Ok(place)) => Ok(place),
            _ => Err(Stop::Busy(self.each)),
        }
    }
}

/// What a job's page has said of itself.
struct Heard {
    /// When the page was opened.
    opened: Instant,
    asked_its_job: bool,
    /// The last time it said it is there. A job run in this process never does:
    /// its thread's end is told by the host.
    here: Option<Instant>,
}

/// One job whose page is open.
struct Open {
    kind: Arc<dyn JobKind>,
    bounds: Bounds,
    token: String,
    answer: Mutex<Option<oneshot::Sender<Answer>>>,
    heard: Mutex<Heard>,
    others: Mutex<HashSet<Series>>,
    reads: AtomicUsize,
    /// Ends with the job, and a read of bars still under way with it.
    over: CancellationToken,
}

impl Open {
    /// Whether the page is taken to be gone.
    fn silent(&self, now: Instant) -> bool {
        let heard = self.heard.lock();
        match heard.here {
            Some(last) => now.duration_since(last) > SILENCE,
            None => !heard.asked_its_job && now.duration_since(heard.opened) > FIRST_WORD,
        }
    }

    /// The first answer counts; whether this was it.
    fn settle(&self, answer: Answer) -> bool {
        match self.answer.lock().take() {
            Some(waiting) => waiting.send(answer).is_ok(),
            None => false,
        }
    }
}

/// The bars a page asks for, as it names them; none of the three is the job's
/// own series.
#[derive(Debug, Default)]
pub struct BarsQuery {
    pub symbol: Option<String>,
    pub exchange: Option<String>,
    pub interval: Option<String>,
    pub warm: bool,
}

/// The app's short script jobs.
#[derive(Default)]
pub struct ScriptJobs {
    seat: RwLock<Option<Arc<Seat>>>,
    open: Mutex<HashMap<String, Arc<Open>>>,
    /// Cancelled at a sign-out and replaced; a job holds the one it began under.
    life: Mutex<CancellationToken>,
    closing: AtomicBool,
}

/// One job's page, closed when this is dropped.
struct Page<'a> {
    jobs: &'a ScriptJobs,
    host: &'a dyn RunnerHost,
    id: String,
    open: Arc<Open>,
}

impl Drop for Page<'_> {
    fn drop(&mut self) {
        self.jobs.open.lock().remove(&self.id);
        self.open.over.cancel();
        self.host.close(&self.id);
    }
}

impl ScriptJobs {
    /// Where jobs run from now on, `at_once` of them in the whole app.
    pub fn set_host(&self, host: Arc<dyn RunnerHost>, at_once: usize) {
        *self.seat.write() = Some(Arc::new(Seat::new(host, at_once)));
    }

    /// Jobs whose page is open.
    pub fn open_count(&self) -> usize {
        self.open.lock().len()
    }

    /// Run one job to its answer. Dropping this ends the job too.
    pub async fn run(
        &self,
        ctx: &AppState,
        kind: Arc<dyn JobKind>,
        cancel: &CancellationToken,
    ) -> Answer {
        // Before anything else is asked, so a sign-out after it ends this job.
        let life = self.life.lock().clone();
        if self.closing.load(Ordering::SeqCst) {
            return Err(Stop::NotStarted(CLOSING.into()));
        }
        if ctx.signed_in_user().is_none() {
            return Err(Stop::Cancelled);
        }
        let seat = self
            .seat
            .read()
            .clone()
            .ok_or_else(|| Stop::NotStarted(NO_HOST.into()))?;
        let bounds = kind.bounds().within_ceilings();
        let _place = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Stop::Cancelled),
            _ = life.cancelled() => return Err(Stop::Cancelled),
            place = seat.place(kind.places(), bounds.wait) => place?,
        };
        let deadline = Instant::now() + bounds.time;
        let (page, answer) = self.open(&seat, kind, bounds)?;
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(Stop::Cancelled),
            _ = life.cancelled() => Err(Stop::Cancelled),
            answer = answer => answer.unwrap_or(Err(Stop::Failed)),
            _ = tokio::time::sleep_until(deadline) => Err(Stop::TimedOut(bounds.time)),
            _ = gone_quiet(&page.open) => Err(Stop::Silent),
        }
    }

    /// Open a page for the job, with a secret of its own.
    fn open<'a>(
        &'a self,
        seat: &'a Seat,
        kind: Arc<dyn JobKind>,
        bounds: Bounds,
    ) -> Result<(Page<'a>, oneshot::Receiver<Answer>), Stop> {
        let (tell, answer) = oneshot::channel();
        let name = kind.places().name();
        let open = Arc::new(Open {
            kind,
            bounds,
            token: random_hex::<32>(),
            answer: Mutex::new(Some(tell)),
            heard: Mutex::new(Heard {
                opened: Instant::now(),
                asked_its_job: false,
                here: None,
            }),
            others: Mutex::new(HashSet::new()),
            reads: AtomicUsize::new(0),
            over: CancellationToken::new(),
        });
        let id = format!("{}-{}", name, random_hex::<8>());
        self.open.lock().insert(id.clone(), open.clone());
        let launch = Launch {
            run_id: id.clone(),
            page: format!("/openscript-job.html#run={}&token={}", id, open.token),
            title: format!("OpenScript {}", name),
            script: name.to_string(),
        };
        // From here on the page is closed and forgotten however this ends.
        let page = Page {
            jobs: self,
            host: &*seat.host,
            id,
            open,
        };
        seat.host.open(&launch).map_err(Stop::NotStarted)?;
        Ok((page, answer))
    }

    /// End every job: the trader signed out. Later ones may start again.
    pub fn end_all(&self) {
        let ended = std::mem::take(&mut *self.life.lock());
        ended.cancel();
        let Some(seat) = self.seat.read().clone() else {
            return;
        };
        // The pages go now, not when each job's own task is next run.
        let ids: Vec<String> = self.open.lock().drain().map(|(id, _)| id).collect();
        for id in ids {
            seat.host.close(&id);
        }
    }

    /// End every job for good: OpenAlgo is closing.
    pub fn shutdown(&self) {
        self.closing.store(true, Ordering::SeqCst);
        self.end_all();
    }

    // -------------------------------------------------------- the page

    /// The job a page speaks for, if its secret is that job's.
    fn page(&self, id: &str, token: &str) -> Option<Arc<Open>> {
        let open = self.open.lock().get(id).cloned()?;
        crate::server::form::tokens_match(token, &open.token).then_some(open)
    }

    /// What the page is to do.
    pub fn page_job(&self, id: &str, token: &str) -> Option<Value> {
        let open = self.page(id, token)?;
        open.heard.lock().asked_its_job = true;
        Some(json!({
            "status": "success",
            "kind": open.kind.places().name(),
            "job": open.kind.job(),
        }))
    }

    /// The page says it is there.
    pub fn page_here(&self, id: &str, token: &str) -> bool {
        let Some(open) = self.page(id, token) else {
            return false;
        };
        open.heard.lock().here = Some(Instant::now());
        true
    }

    /// Bars for the page, or a sentence on why there are none.
    pub async fn page_bars(
        &self,
        ctx: &AppState,
        id: &str,
        token: &str,
        query: BarsQuery,
    ) -> Option<Result<Value, String>> {
        let open = self.page(id, token)?;
        tokio::select! {
            biased;
            _ = open.over.cancelled() => None,
            read = bars_for(ctx, &open, query) => Some(read),
        }
    }

    /// The largest body this page's answer may have, or nothing for a page that
    /// is not running.
    pub fn page_answer_limit(&self, id: &str, token: &str) -> Option<usize> {
        self.page(id, token).map(|open| open.bounds.answer_bytes)
    }

    /// The page's answer, or why it has none. Whether it was taken: a job has
    /// one answer.
    pub fn page_answer(&self, id: &str, token: &str, answer: Answer) -> bool {
        self.page(id, token).is_some_and(|open| open.settle(answer))
    }
}

/// Waits until the page is taken to be gone.
async fn gone_quiet(open: &Open) {
    let mut every = tokio::time::interval(LOOK_EVERY);
    loop {
        every.tick().await;
        if open.silent(Instant::now()) {
            return;
        }
    }
}

async fn bars_for(ctx: &AppState, open: &Open, query: BarsQuery) -> Result<Value, String> {
    if open.reads.fetch_add(1, Ordering::SeqCst) >= MAX_READS {
        return Err("This script asked for bars too many times.".into());
    }
    let asked = asked_of(open, query)?;
    let span = open.kind.span(&asked)?;
    let read = bars::read(ctx, &asked.series, span).await?;
    let source = read.source;
    let rows = open.kind.take(&asked, read)?;
    if rows.len() > open.bounds.bars {
        return Err(format!(
            "{} on {} has {} bars of {} in that period, and one run may read {}. Use a longer interval or a shorter period.",
            asked.series.symbol,
            asked.series.exchange,
            rows.len(),
            asked.series.interval,
            open.bounds.bars
        ));
    }
    Ok(json!({"status": "success", "data": rows, "source": source}))
}

/// The series a query names, counted where it is not the job's own.
fn asked_of(open: &Open, query: BarsQuery) -> Result<Asked, String> {
    let own = open.kind.series();
    let named = [&query.symbol, &query.exchange, &query.interval];
    if named.iter().all(|one| one.is_none()) {
        return Ok(Asked {
            series: own,
            own: true,
            warm: query.warm,
        });
    }
    if named
        .iter()
        .any(|one| one.as_ref().is_some_and(|name| name.len() > 64))
    {
        return Err("That is not an instrument OpenAlgo knows.".into());
    }
    let series = Series {
        symbol: query.symbol.unwrap_or(own.symbol.clone()),
        exchange: query.exchange.unwrap_or(own.exchange.clone()),
        interval: query.interval.unwrap_or(own.interval.clone()),
    };
    if series != own {
        let mut others = open.others.lock();
        if !others.contains(&series) && others.len() >= open.bounds.other_series {
            return Err(format!(
                "A script may read at most {} other series.",
                open.bounds.other_series
            ));
        }
        others.insert(series.clone());
    }
    Ok(Asked {
        own: false,
        series,
        warm: query.warm,
    })
}

fn random_hex<const N: usize>() -> String {
    use rand::RngCore;
    let mut bytes = [0u8; N];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}
