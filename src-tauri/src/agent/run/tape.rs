//! One answer's tape: every frame it has written, kept so a page can leave
//! and come back while the answer is being written (the web's
//! `services/agent/live_turns.LiveTurn`, openalgo#2604).
//!
//! The run writes frames and never waits for a page. A page is a
//! [`Follower`]: it reads the tape from the frame it asks for, then goes on
//! live. An answer in the chat or the chart panel goes on when its last
//! follower leaves; a spoken one stops, since nobody hears it.
//!
//! A tape holds at most [`MAX_TAPE_BYTES`]. Past that its frames are
//! dropped and followers are told to wait for the stored answer; the answer
//! itself goes on.

use super::steering::Steering;
use crate::agent::contract::frames::{sse, DoneReason, ErrorKind, Frame};
use axum::body::Bytes;
use parking_lot::Mutex;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::watch;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// The most one answer's frames may hold (the web's `MAX_TAPE_BYTES`).
pub const MAX_TAPE_BYTES: usize = 32 * 1024 * 1024;

/// What a frame costs besides its text, counted so that a long answer of
/// one-word frames is bounded by what it really holds.
const FRAME_OVERHEAD: usize = 64;

/// What a follower of an answer past [`MAX_TAPE_BYTES`] reads (the web's
/// `TAPE_FULL_MESSAGE`).
pub const TAPE_FULL_MESSAGE: &str =
    "This answer is too long to show again while it runs. It appears in the chat when it finishes.";

/// How far an answer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Phase {
    /// The model or a tool is working.
    Writing,
    /// The last frame is known; the answer is being stored.
    Ending,
    /// The answer is in the chat; its last frame may still go out.
    Stored,
    /// Nothing more comes.
    Over,
}

struct Tape {
    frames: Vec<Bytes>,
    bytes: usize,
    /// Past [`MAX_TAPE_BYTES`]: nothing is kept any more.
    full: bool,
    phase: Phase,
    ended_at: Option<Instant>,
    /// Drop the tape when the answer ends (a sign-out, a deleted chat).
    forgotten: bool,
    followers: usize,
    /// The signed-in sessions that started or followed it: only they may
    /// stop it (D-015) and read on.
    sessions: HashSet<String>,
}

/// One answer being written, or one that just ended.
pub struct LiveTurn {
    pub conversation: i64,
    run_id: String,
    /// The browser session that asked or approved; it ends with it.
    started_by: String,
    /// Whether it goes on when nobody follows it.
    goes_on: bool,
    cancel: CancellationToken,
    /// Whether the pages were last told that it is being written.
    told_running: AtomicBool,
    /// What the trader sends into it.
    steering: Steering,
    tape: Mutex<Tape>,
    /// Moves on every change of the tape.
    news: watch::Sender<()>,
}

/// What a follower finds at its place on the tape.
enum Read {
    Frame(Bytes),
    /// Too long to show; the stored answer comes when it ends.
    Full,
    /// The session of this page has ended: it reads nothing more.
    SignedOut,
    Over,
    NotYet,
}

impl LiveTurn {
    pub(super) fn new(conversation: i64, run_id: &str, session: &str, goes_on: bool) -> LiveTurn {
        LiveTurn {
            conversation,
            run_id: run_id.to_string(),
            started_by: session.to_string(),
            goes_on,
            cancel: CancellationToken::new(),
            told_running: AtomicBool::new(false),
            steering: Steering::default(),
            tape: Mutex::new(Tape {
                frames: Vec::new(),
                bytes: 0,
                full: false,
                phase: Phase::Writing,
                ended_at: None,
                forgotten: false,
                followers: 0,
                sessions: HashSet::from([session.to_string()]),
            }),
            news: watch::Sender::new(()),
        }
    }

    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    /// The messages sent into it.
    pub fn steering(&self) -> &Steering {
        &self.steering
    }

    pub fn goes_on(&self) -> bool {
        self.goes_on
    }

    /// The run's own stop signal, which its tools watch too.
    pub fn cancel_token(&self) -> CancellationToken {
        self.cancel.clone()
    }

    /// Ask it to stop; it stores what it has.
    pub fn stop(&self) {
        self.cancel.cancel();
    }

    /// Stop it and keep nothing of it for a page to read.
    pub(super) fn stop_and_forget(&self) {
        self.tape.lock().forgotten = true;
        self.cancel.cancel();
    }

    /// Browser sessions ended. An answer one of them started stops, though
    /// another session follows it: what it would still do, and an order it
    /// was approved to place, was asked for by a session that is signed out.
    /// Their pages read nothing more of it, and it is forgotten once nobody
    /// signed in has read it. Whether it stopped.
    pub(super) fn sessions_ended(&self, ended: &[String]) -> bool {
        self.steering.sessions_ended(ended);
        let stops = ended.contains(&self.started_by);
        if stops {
            self.cancel.cancel();
        }
        let mut t = self.tape.lock();
        t.sessions.retain(|s| !ended.contains(s));
        t.forgotten |= t.sessions.is_empty();
        let running = t.phase < Phase::Stored;
        drop(t);
        self.news.send_replace(());
        stops && running
    }

    /// Whether the session that started it is signed out.
    pub fn starter_signed_out(&self) -> bool {
        !self.tape.lock().sessions.contains(&self.started_by)
    }

    /// Whether `session` started or followed it, and so may stop it.
    pub fn may_be_stopped_by(&self, session: &str) -> bool {
        self.tape.lock().sessions.contains(session)
    }

    /// Whether its answer is not in the chat yet.
    pub fn is_running(&self) -> bool {
        self.tape.lock().phase < Phase::Stored
    }

    /// Whether it was told to stop or has ended and is only being stored:
    /// the next question need not wait for the model.
    pub fn is_settling(&self) -> bool {
        self.cancel.is_cancelled() || self.tape.lock().phase >= Phase::Ending
    }

    /// Whether this is news to the pages, who are told each change once.
    pub(super) fn turns_to(&self, running: bool) -> bool {
        self.told_running.swap(running, Ordering::SeqCst) != running
    }

    /// Whether anything was written (a chat only held for an edit was not
    /// answered).
    pub(super) fn has_frames(&self) -> bool {
        let t = self.tape.lock();
        t.full || !t.frames.is_empty()
    }

    /// The frames' size, for the budget of the tapes kept after their end.
    pub(super) fn bytes(&self) -> usize {
        self.tape.lock().bytes
    }

    /// Whether a page may still read it: running, or over for less than
    /// `kept_for`.
    pub(super) fn is_readable(&self, now: Instant, kept_for: std::time::Duration) -> bool {
        let t = self.tape.lock();
        !t.forgotten
            && t.ended_at
                .is_none_or(|at| now.saturating_duration_since(at) < kept_for)
    }

    pub(super) fn is_over(&self) -> bool {
        self.tape.lock().phase == Phase::Over
    }

    /// Write one frame; never waits.
    pub fn push(&self, frame: &Frame) {
        let mut t = self.tape.lock();
        if t.full || t.phase == Phase::Over {
            return;
        }
        let chunk = Bytes::from(sse(frame));
        let size = chunk.len() + FRAME_OVERHEAD;
        if t.bytes + size > MAX_TAPE_BYTES {
            t.full = true;
            t.frames = Vec::new();
            t.bytes = 0;
        } else {
            t.bytes += size;
            t.frames.push(chunk);
        }
        drop(t);
        self.news.send_replace(());
    }

    /// The run is done and only stores its answer from here: it takes no
    /// message any more.
    pub fn ending(&self) {
        self.steering.close();
        self.move_to(Phase::Ending);
    }

    pub(super) fn stored(&self) {
        self.move_to(Phase::Stored);
    }

    pub(super) fn over(&self) {
        self.move_to(Phase::Over);
    }

    fn move_to(&self, phase: Phase) {
        let mut t = self.tape.lock();
        if phase <= t.phase {
            return;
        }
        t.phase = phase;
        if phase == Phase::Over {
            t.ended_at = Some(Instant::now());
        }
        drop(t);
        self.news.send_replace(());
    }

    /// Let a browser session that did not start it read it, and so stop it.
    /// The registry asks first, under its lock, whether it is signed in.
    pub(super) fn let_read(&self, session: &str) {
        self.tape.lock().sessions.insert(session.to_string());
    }

    /// Follow it from frame `after` on, on behalf of a browser session. This
    /// lets nobody read: a session that may not, or that ended just before,
    /// reads only that the answer was cancelled.
    pub fn follow(self: &Arc<Self>, after: usize, session: &str) -> Follower {
        self.tape.lock().followers += 1;
        Follower {
            news: self.news.subscribe(),
            turn: self.clone(),
            session: session.to_string(),
            at: after,
            told_why: false,
        }
    }

    fn read(&self, at: usize, session: &str) -> Read {
        let t = self.tape.lock();
        if !t.sessions.contains(session) {
            Read::SignedOut
        } else if t.full {
            Read::Full
        } else if let Some(frame) = t.frames.get(at) {
            Read::Frame(frame.clone())
        } else if t.phase == Phase::Over {
            Read::Over
        } else {
            Read::NotYet
        }
    }

    fn left(&self) {
        let mut t = self.tape.lock();
        t.followers = t.followers.saturating_sub(1);
        let alone = t.followers == 0 && t.phase == Phase::Writing;
        drop(t);
        if alone && !self.goes_on {
            tracing::info!(
                "Nobody follows Agent run {} any more; stopping it",
                self.run_id
            );
            self.cancel.cancel();
        }
    }
}

/// One page reading an answer. Dropping it leaves the answer.
pub struct Follower {
    turn: Arc<LiveTurn>,
    session: String,
    news: watch::Receiver<()>,
    at: usize,
    /// It was told why it reads no more.
    told_why: bool,
}

impl Drop for Follower {
    fn drop(&mut self) {
        self.turn.left();
    }
}

impl Follower {
    /// The next frame as it goes over the wire, waiting for it; `None` once
    /// the answer is over. A page whose session has ended reads only that it
    /// was cancelled. Dropping the wait loses no frame.
    pub async fn next(&mut self) -> Option<Bytes> {
        loop {
            self.news.borrow_and_update();
            match self.turn.read(self.at, &self.session) {
                Read::Frame(chunk) => {
                    self.at += 1;
                    return Some(chunk);
                }
                Read::Full | Read::SignedOut if self.told_why => return None,
                Read::Full => {
                    self.told_why = true;
                    return Some(too_long());
                }
                Read::SignedOut => {
                    self.told_why = true;
                    return Some(Bytes::from(sse(&Frame::Done {
                        reason: DoneReason::Cancelled,
                    })));
                }
                Read::Over => return None,
                // The sender lives in the turn this follower holds.
                Read::NotYet => self.news.changed().await.ok()?,
            }
        }
    }
}

/// What a follower of a tape past its bound reads, and nothing after it.
fn too_long() -> Bytes {
    let told = sse(&Frame::Error {
        message: TAPE_FULL_MESSAGE.into(),
        kind: ErrorKind::Internal,
    });
    let done = sse(&Frame::Done {
        reason: DoneReason::Incomplete,
    });
    Bytes::from(told + &done)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(goes_on: bool) -> Arc<LiveTurn> {
        Arc::new(LiveTurn::new(1, "r1", "a", goes_on))
    }

    fn token(text: &str) -> Frame {
        Frame::Token { delta: text.into() }
    }

    async fn read_all(mut f: Follower) -> String {
        let mut all = String::new();
        while let Some(chunk) = f.next().await {
            all.push_str(std::str::from_utf8(&chunk).unwrap());
        }
        all
    }

    /// The web's `test_a_page_that_comes_back_sees_the_whole_answer_then_the_live_one`
    /// and `test_a_follower_starts_after_what_it_already_has`.
    #[tokio::test]
    async fn a_page_reads_what_it_missed_and_then_goes_on_live() {
        let t = turn(true);
        t.push(&token("one"));
        t.push(&token("two"));
        let from_start = tokio::spawn(read_all(t.follow(0, "a")));
        let from_second = tokio::spawn(read_all(t.follow(1, "a")));
        tokio::task::yield_now().await;
        t.push(&token("three"));
        t.over();
        let all = from_start.await.unwrap();
        assert_eq!(all.matches("data: ").count(), 3, "{}", all);
        assert!(all.find("one") < all.find("two") && all.find("two") < all.find("three"));
        let later = from_second.await.unwrap();
        assert!(!later.contains("one") && later.contains("two") && later.contains("three"));
    }

    /// The web's `test_a_chat_turn_goes_on_with_nobody_following` and
    /// `test_another_surfaces_turn_stops_once_its_page_leaves`.
    #[test]
    fn a_chat_goes_on_without_a_page_and_a_spoken_answer_does_not() {
        let chat = turn(true);
        drop(chat.follow(0, "a"));
        assert!(!chat.cancel_token().is_cancelled());
        let spoken = turn(false);
        let (one, two) = (spoken.follow(0, "a"), spoken.follow(0, "a"));
        drop(one);
        assert!(!spoken.cancel_token().is_cancelled(), "one still listens");
        drop(two);
        assert!(spoken.cancel_token().is_cancelled());
    }

    #[test]
    fn a_spoken_answer_that_ended_is_not_stopped_by_leaving_it() {
        let spoken = turn(false);
        let f = spoken.follow(0, "a");
        spoken.ending();
        drop(f);
        assert!(!spoken.cancel_token().is_cancelled());
    }

    /// The web's `test_a_tape_past_its_cap_tells_the_page_to_wait_for_the_stored_answer`.
    #[tokio::test]
    async fn an_answer_too_long_to_keep_says_so_and_goes_on() {
        let t = turn(true);
        let big = "x".repeat(MAX_TAPE_BYTES / 4);
        for _ in 0..5 {
            t.push(&token(&big));
        }
        assert_eq!(t.bytes(), 0, "nothing is kept past the bound");
        assert!(!t.cancel_token().is_cancelled() && t.is_running());
        let read = read_all(t.follow(0, "a")).await;
        assert!(read.contains(TAPE_FULL_MESSAGE), "{}", read);
        assert!(read.contains("\"incomplete\""));
        t.push(&token("more"));
        assert_eq!(t.bytes(), 0);
    }

    #[test]
    fn only_a_session_that_started_or_follows_it_may_stop_it() {
        let t = turn(true);
        assert!(t.may_be_stopped_by("a"));
        assert!(!t.may_be_stopped_by("b"));
        let _f = t.follow(0, "b");
        assert!(!t.may_be_stopped_by("b"), "nobody let b read");
        t.let_read("b");
        assert!(t.may_be_stopped_by("b"));
    }

    /// Its session ended while the answer was being prepared: the run still
    /// opens its tape, and the page reads none of it.
    #[tokio::test]
    async fn following_gives_back_nothing_that_a_sign_out_took() {
        let t = turn(true);
        assert!(t.sessions_ended(&["a".to_string()]));
        let page = t.follow(0, "a");
        t.push(&token("one"));
        t.over();
        assert!(t.starter_signed_out() && !t.may_be_stopped_by("a"));
        assert_eq!(
            read_all(page).await,
            sse(&Frame::Done {
                reason: DoneReason::Cancelled
            })
        );
    }

    /// D-015 with sign-outs: the answer of a session that ended stops though
    /// another follows it; one that only followed takes only itself away.
    #[tokio::test]
    async fn an_answer_ends_with_the_session_that_started_it() {
        let ended = |s: &str| [s.to_string()];
        let t = turn(true);
        t.push(&token("one"));
        t.let_read("b");
        let (mut starter, mut other) = (t.follow(0, "a"), t.follow(0, "b"));
        assert!(starter.next().await.is_some() && other.next().await.is_some());
        // Session b signs out while its page waits for the next frame.
        let waits = tokio::spawn(async move { other.next().await });
        tokio::task::yield_now().await;
        assert!(!t.sessions_ended(&ended("b")), "it goes on");
        let told = waits.await.unwrap().expect("b reads that it is over");
        assert!(told.ends_with(b"{\"type\":\"done\",\"reason\":\"cancelled\"}\n\n"));
        assert!(!t.may_be_stopped_by("b") && !t.starter_signed_out());
        assert!(!t.cancel_token().is_cancelled());
        // Session c follows when a, which asked, signs out.
        t.let_read("c");
        let mut third = t.follow(0, "c");
        assert!(t.sessions_ended(&ended("a")));
        assert!(t.cancel_token().is_cancelled() && t.starter_signed_out());
        t.push(&token("two"));
        let read = read_all(starter).await;
        assert!(
            !read.contains("two") && read.contains("cancelled"),
            "{}",
            read
        );
        assert!(third.next().await.is_some() && third.next().await.is_some());
        let soon = std::time::Duration::from_secs(1);
        assert!(t.is_readable(Instant::now(), soon));
        t.sessions_ended(&ended("c"));
        assert!(!t.is_readable(Instant::now(), soon), "nobody is left");
    }
}
