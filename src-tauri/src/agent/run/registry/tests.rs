use super::*;
use crate::agent::contract::frames::Frame;
use crate::agent::run::steering::Switches;

fn reg() -> Arc<LiveTurns> {
    Arc::new(LiveTurns::default())
}

/// A question asked by session `a`, which is signed in.
async fn ask(
    reg: &Arc<LiveTurns>,
    conversation: i64,
    run_id: &str,
    goes_on: bool,
) -> Result<Answering, NotBegun> {
    ask_by(reg, conversation, run_id, goes_on, "a", &|| true).await
}

async fn ask_by(
    reg: &Arc<LiveTurns>,
    conversation: i64,
    run_id: &str,
    goes_on: bool,
    session: &str,
    signed_in: &(dyn Fn() -> bool + Send + Sync),
) -> Result<Answering, NotBegun> {
    reg.begin(Ask {
        conversation,
        run_id,
        session,
        signed_in,
        goes_on,
    })
    .await
}

/// Follow from the start, by a session that is signed in.
fn follow(reg: &LiveTurns, conversation: i64, session: &str) -> Option<Follower> {
    reg.follow(conversation, 0, session, &|| true).unwrap()
}

fn write(a: &Answering, text: &str) {
    a.turn().push(&Frame::Token { delta: text.into() });
}

/// D-015: the web cancelled any run id from any session. A session that
/// follows the answer may stop it as well as the one that started it.
#[tokio::test]
async fn only_a_session_that_reads_an_answer_can_stop_it() {
    let reg = reg();
    let a = ask(&reg, 1, "r1", true).await.unwrap();
    let token = a.turn().cancel_token();
    assert!(!reg.cancel("r1", "b"));
    assert!(!token.is_cancelled());
    let _reads = follow(&reg, 1, "b").unwrap();
    assert!(reg.cancel("r1", "b"));
    assert!(token.is_cancelled());
}

/// Its request was let in, and then it was signed out.
#[tokio::test]
async fn a_session_that_ended_meanwhile_follows_nothing() {
    let reg = reg();
    let a = ask(&reg, 1, "r1", true).await.unwrap();
    write(&a, "one");
    let refused = reg.follow(1, 0, "b", &|| false);
    assert_eq!(refused.err(), Some(SignedOut));
    assert!(!reg.cancel("r1", "b"), "it is not one of its pages");
    assert!(follow(&reg, 1, "b").is_some());
}

/// The web's `live_turns.begin`; a question for a chat that answers goes the
/// way of `crate::agent::follow_ups`.
#[tokio::test]
async fn a_chat_answers_one_question_at_a_time_and_another_chat_is_free() {
    let reg = reg();
    let _a = ask(&reg, 1, "r1", true).await.unwrap();
    assert_eq!(ask(&reg, 1, "r2", true).await.err(), Some(NotBegun::Busy));
    assert!(ask(&reg, 2, "r3", true).await.is_ok());
}

/// The web's `test_a_turn_asked_to_stop_does_not_hold_back_the_next_question`:
/// here it waits until the stopped answer is in the chat, so the two are
/// never written at once.
#[tokio::test]
async fn the_next_question_waits_for_a_stopped_answer_to_be_stored() {
    let reg = reg();
    let a = ask(&reg, 1, "r1", true).await.unwrap();
    a.turn().stop();
    let next = tokio::spawn({
        let reg = reg.clone();
        async move { ask(&reg, 1, "r2", true).await }
    });
    tokio::task::yield_now().await;
    assert!(!next.is_finished(), "the stopped answer is not stored yet");
    reg.stored(a.turn());
    assert!(next.await.unwrap().is_ok());
}

#[tokio::test(start_paused = true)]
async fn a_stopped_answer_that_never_ends_refuses_the_next_question() {
    let reg = reg();
    let a = ask(&reg, 1, "r1", true).await.unwrap();
    a.turn().stop();
    assert_eq!(ask(&reg, 1, "r2", true).await.err(), Some(NotBegun::Busy));
}

#[tokio::test]
async fn a_spoken_question_stops_the_spoken_answer_before_it() {
    let reg = reg();
    let a = ask(&reg, 1, "r1", false).await.unwrap();
    let token = a.turn().cancel_token();
    let next = tokio::spawn({
        let reg = reg.clone();
        async move { ask(&reg, 1, "r2", false).await }
    });
    tokio::task::yield_now().await;
    assert!(token.is_cancelled());
    drop(a);
    assert!(next.await.unwrap().is_ok());
}

#[tokio::test]
async fn every_answer_stops_at_sign_out_and_no_tape_is_left() {
    let reg = reg();
    let a = ask(&reg, 1, "r1", true).await.unwrap();
    let b = ask(&reg, 2, "r2", true).await.unwrap();
    let ended = ask(&reg, 3, "r3", true).await.unwrap();
    write(&a, "x");
    write(&ended, "x");
    drop(ended);
    assert_eq!(reg.stop_all(), 2);
    assert!(a.turn().cancel_token().is_cancelled() && b.turn().cancel_token().is_cancelled());
    assert!(follow(&reg, 3, "a").is_none(), "an ended tape is dropped");
    assert!(follow(&reg, 1, "a").is_none());
    drop((a, b));
    assert_eq!(reg.tapes(), 0);
}

/// A question whose checks were still going on when its session ended must
/// not answer behind it, nor one that waits for the answer before it.
#[tokio::test]
async fn a_question_of_a_session_that_ended_is_refused() {
    let reg = reg();
    let late = ask_by(&reg, 1, "r1", true, "a", &|| false).await;
    assert_eq!(late.err(), Some(NotBegun::SignedOut));
    assert_eq!(reg.tapes(), 0, "the chat is not held");
    let first = ask(&reg, 1, "r1", true).await.unwrap();
    first.turn().stop();
    let signed_in = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let next = tokio::spawn({
        let (reg, signed_in) = (reg.clone(), signed_in.clone());
        async move {
            let ask = || signed_in.load(std::sync::atomic::Ordering::SeqCst);
            ask_by(&reg, 1, "r2", true, "b", &ask).await.err()
        }
    });
    tokio::task::yield_now().await;
    signed_in.store(false, std::sync::atomic::Ordering::SeqCst);
    drop(first);
    assert_eq!(next.await.unwrap(), Some(NotBegun::SignedOut));
}

#[tokio::test]
async fn a_session_that_ends_takes_its_own_answers_and_no_others() {
    let reg = reg();
    let mine = ask(&reg, 1, "r1", true).await.unwrap();
    let theirs = ask_by(&reg, 2, "r2", true, "b", &|| true).await.unwrap();
    let ended = ask(&reg, 3, "r3", true).await.unwrap();
    write(&ended, "x");
    drop(ended);
    let mut follows = follow(&reg, 2, "a").unwrap();
    reg.sessions_ended(&["a".into()]);
    assert!(mine.turn().cancel_token().is_cancelled());
    assert!(!theirs.turn().cancel_token().is_cancelled());
    let told = follows.next().await.unwrap();
    assert!(told.ends_with(b"\"cancelled\"}\n\n"), "signed out");
    assert!(follows.next().await.is_none(), "it reads no more");
    assert!(!reg.cancel("r2", "a"), "and stops nothing");
    assert!(!reg.is_readable(3), "nobody signed in has read it");
}

/// The web's `test_only_the_owner_follows_and_a_finished_turn_is_kept_for_a_moment`
/// and `test_a_stored_answer_is_not_running_though_its_drive_has_not_ended`.
#[tokio::test(start_paused = true)]
async fn an_ended_answer_can_be_read_for_two_minutes() {
    let reg = reg();
    let a = ask(&reg, 1, "r1", true).await.unwrap();
    write(&a, "x");
    reg.stored(a.turn());
    assert!(!reg.is_running(1) && reg.running_ids().is_empty());
    drop(a);
    assert!(follow(&reg, 1, "a").is_some());
    tokio::time::advance(KEPT_FOR).await;
    assert!(follow(&reg, 1, "a").is_none());
    reg.sweep();
    assert_eq!(reg.tapes(), 0);
}

#[tokio::test]
async fn ended_answers_are_kept_within_a_count_and_a_size() {
    let reg = reg();
    for i in 0..(MAX_KEPT as i64 + 5) {
        let a = ask(&reg, i, "r", true).await.unwrap();
        write(&a, "x");
    }
    assert_eq!(reg.tapes(), MAX_KEPT);
    assert!(follow(&reg, 0, "a").is_none(), "the oldest went");
    assert!(follow(&reg, MAX_KEPT as i64 + 4, "a").is_some());
    let big = "x".repeat(MAX_KEPT_BYTES / 3);
    for i in 100..104 {
        let a = ask(&reg, i, "r", true).await.unwrap();
        write(&a, &big);
    }
    assert_eq!(reg.tapes(), 2, "a third large one would pass the budget");
}

#[tokio::test]
async fn a_deleted_chat_stops_its_answer_and_keeps_no_tape() {
    let reg = reg();
    let a = ask(&reg, 1, "r1", true).await.unwrap();
    let b = ask(&reg, 2, "r2", true).await.unwrap();
    write(&a, "x");
    reg.stop(1);
    assert!(a.turn().cancel_token().is_cancelled());
    assert!(!b.turn().cancel_token().is_cancelled());
    drop(a);
    assert!(follow(&reg, 1, "a").is_none());
}

#[tokio::test]
async fn a_chat_held_for_an_edit_leaves_no_tape() {
    let reg = reg();
    drop(ask(&reg, 1, "", true).await.unwrap());
    assert_eq!(reg.tapes(), 0);
}

#[tokio::test]
async fn a_waiter_learns_when_the_last_answer_ends() {
    let reg = reg();
    reg.wait_idle().await;
    let guard = ask(&reg, 1, "r1", true).await.unwrap();
    let waiter = tokio::spawn({
        let reg = reg.clone();
        async move { reg.wait_idle().await }
    });
    tokio::task::yield_now().await;
    assert!(!waiter.is_finished(), "an answer is still live");
    drop(guard);
    waiter.await.unwrap();
}

/// What the pages are told, in order.
fn told_by(reg: &Arc<LiveTurns>) -> Arc<Mutex<Vec<(i64, bool)>>> {
    let told = Arc::new(Mutex::new(Vec::new()));
    reg.on_change({
        let (told, reg) = (told.clone(), Arc::downgrade(reg));
        move |conversation, running| {
            // It may ask the registry: no lock is held while it is told.
            let now = reg.upgrade().map(|r| r.is_running(conversation));
            assert_eq!(now, Some(running));
            told.lock().push((conversation, running));
        }
    });
    told
}

/// The web's `test_a_turn_is_announced_when_it_starts_and_once_when_it_ends`.
#[tokio::test]
async fn an_answer_is_told_when_it_starts_and_once_when_it_ends() {
    let reg = reg();
    let told = told_by(&reg);
    let a = ask(&reg, 41, "r1", true).await.unwrap();
    a.started();
    write(&a, "x");
    reg.stored(a.turn());
    drop(a);
    assert_eq!(*told.lock(), [(41, true), (41, false)]);
}

/// The web's `test_a_turn_that_ends_without_an_answer_is_announced_as_ended`.
#[tokio::test]
async fn an_answer_that_was_never_stored_is_told_as_ended() {
    let reg = reg();
    let told = told_by(&reg);
    let a = ask(&reg, 42, "r1", true).await.unwrap();
    a.started();
    drop(a);
    assert_eq!(*told.lock(), [(42, true), (42, false)]);
}

#[tokio::test]
async fn a_chat_only_held_for_an_edit_is_told_to_nobody() {
    let reg = reg();
    let told = told_by(&reg);
    drop(ask(&reg, 1, "", true).await.unwrap());
    assert!(told.lock().is_empty());
}

/// The web's `test_a_turn_that_ends_beside_a_newer_one_leaves_the_queue_to_it`:
/// told once the chat can take its next question, so the next one is never
/// begun beside the answer that just ended.
#[tokio::test]
async fn a_chat_is_told_free_when_its_answer_is_over_and_not_after_an_edit() {
    let reg = reg();
    let free = Arc::new(Mutex::new(Vec::new()));
    reg.on_free({
        let (free, reg) = (free.clone(), Arc::downgrade(&reg));
        move |conversation| {
            let running = reg.upgrade().map(|r| r.is_running(conversation));
            free.lock().push((conversation, running));
        }
    });
    let a = ask(&reg, 1, "r1", true).await.unwrap();
    reg.stored(a.turn());
    assert!(free.lock().is_empty(), "its last frames still go out");
    drop(a);
    assert_eq!(*free.lock(), [(1, Some(false))]);
    drop(ask(&reg, 2, "", true).await.unwrap());
    assert_eq!(free.lock().len(), 1, "an edit's own question follows");
}

fn message(session: &str) -> Steered {
    Steered {
        ids: vec![1],
        words: "and?".into(),
        told: "and?".into(),
        session: session.into(),
    }
}

const ON: Switches = Switches {
    trading: false,
    web_search: true,
    beside_chart: false,
};

#[tokio::test]
async fn a_message_goes_only_into_an_answer_that_is_written_on() {
    let reg = reg();
    let steer = |to: i64| reg.steer(to, message("a"), &|| true);
    assert!(!steer(1), "nothing is answered");
    let a = ask(&reg, 1, "r1", true).await.unwrap();
    assert!(!steer(1), "the run has not begun");
    a.turn().steering().open(ON, None);
    assert!(steer(1));
    assert!(!steer(2), "another chat");
    assert!(!reg.steer(1, message("a"), &|| false), "signed out");
    a.turn().stop();
    assert!(!steer(1), "it was told to stop");
    assert_eq!(a.turn().steering().take().len(), 1);

    let b = ask(&reg, 3, "r2", true).await.unwrap();
    b.turn().steering().open(ON, None);
    b.turn().ending();
    assert!(!steer(3), "it is being stored");
}

/// A message sent at the very moment its session ends is refused or taken
/// out again, never read by the answer another session started.
#[test]
fn a_message_and_the_end_of_its_session_never_miss_each_other() {
    use crate::session::web::WebSessionStore;
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (sessions, turns) = (Arc::new(WebSessionStore::new()), reg());
    let told = turns.clone();
    sessions.on_ended(move |ids| told.sessions_ended(ids));
    let answering = runtime.block_on(ask(&turns, 1, "r1", true)).unwrap();
    answering.turn().steering().open(ON, None);
    let now = chrono::Utc::now();
    for i in 0..500 {
        let s = sessions.create(now);
        sessions.update(&s.id, |x| x.user = Some("trader".into()));
        let start = Arc::new(std::sync::Barrier::new(2));
        let ends = std::thread::spawn({
            let (sessions, start, id) = (sessions.clone(), start.clone(), s.id.clone());
            move || {
                start.wait();
                sessions.remove(&id);
            }
        });
        start.wait();
        turns.steer(1, message(&s.id), &|| sessions.is_signed_in(&s.id, now));
        ends.join().unwrap();
        assert!(answering.turn().steering().take().is_empty(), "round {}", i);
    }
}
