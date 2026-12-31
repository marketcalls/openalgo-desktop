use super::*;
use crate::agent::contract::frames::Frame;

fn reg() -> Arc<LiveTurns> {
    Arc::new(LiveTurns::default())
}

fn at(hhmm: &str) -> DateTime<Utc> {
    format!("2027-01-01T{}:00Z", hhmm).parse().unwrap()
}

/// A question asked now, by session `a`.
async fn ask(
    reg: &Arc<LiveTurns>,
    conversation: i64,
    run_id: &str,
    goes_on: bool,
) -> Result<Answering, NotBegun> {
    let asked = reg.asked(at("04:30"));
    ask_as_of(reg, conversation, run_id, goes_on, asked).await
}

async fn ask_as_of(
    reg: &Arc<LiveTurns>,
    conversation: i64,
    run_id: &str,
    goes_on: bool,
    asked: Asked,
) -> Result<Answering, NotBegun> {
    reg.begin(Ask {
        conversation,
        run_id,
        session: "a",
        goes_on,
        asked,
    })
    .await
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
    let _reads = reg.follow(1, 0, "b").unwrap();
    assert!(reg.cancel("r1", "b"));
    assert!(token.is_cancelled());
}

/// The web queues the second question, which comes with the queue.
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
    assert!(reg.follow(3, 0, "a").is_none(), "an ended tape is dropped");
    assert!(reg.follow(1, 0, "a").is_none());
    drop((a, b));
    assert_eq!(reg.tapes(), 0);
}

/// A question whose checks were still going on when the trader signed out
/// must not answer behind the sign-out.
#[tokio::test]
async fn a_question_being_checked_at_a_sign_out_is_refused() {
    let reg = reg();
    let asked = reg.asked(at("04:30"));
    reg.stop_all();
    let late = ask_as_of(&reg, 1, "r1", true, asked).await;
    assert_eq!(late.err(), Some(NotBegun::SignedOut));
    assert!(ask(&reg, 1, "r2", true).await.is_ok(), "signed in again");
}

#[tokio::test]
async fn the_daily_boundary_ends_yesterdays_answers_only() {
    let reg = reg();
    let (before, after) = (reg.asked(at("21:25")), reg.asked(at("21:35")));
    let old = ask_as_of(&reg, 1, "r1", true, before).await.unwrap();
    let new = ask_as_of(&reg, 2, "r2", true, after).await.unwrap();
    assert_eq!(reg.end_before(at("21:30")), 1);
    assert!(old.turn().cancel_token().is_cancelled());
    assert!(!new.turn().cancel_token().is_cancelled());
    let late = ask_as_of(&reg, 3, "r3", true, before).await;
    assert_eq!(late.err(), Some(NotBegun::SignedOut));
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
    assert!(reg.follow(1, 0, "a").is_some());
    tokio::time::advance(KEPT_FOR).await;
    assert!(reg.follow(1, 0, "a").is_none());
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
    assert!(reg.follow(0, 0, "a").is_none(), "the oldest went");
    assert!(reg.follow(MAX_KEPT as i64 + 4, 0, "a").is_some());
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
    assert!(reg.follow(1, 0, "a").is_none());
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
