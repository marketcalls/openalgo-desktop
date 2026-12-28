//! Close leg while a flip has left something behind: it closes whatever the
//! leg holds and can be closed, and the trader reads which side that was.

use super::*;
use openalgo_desktop_lib::strategy::engine::StopOutcome;

const NO_STOP: &str =
    "Until that is settled, no stop-loss, target or square-off is sent for this position.";

impl Flip {
    /// The run after this flip, and how many orders it has sent.
    async fn after(after: After) -> (Flip, usize) {
        let f = Flip::start(json!([signal_leg(1, "RELIANCE", "both")]), json!({})).await;
        f.flip(after, 990.0).await;
        let n = f.count();
        (f, n)
    }

    async fn close_leg(&self) -> StopOutcome {
        self.t.m.close_leg(self.run, 1, USER).await
    }
}

/// What the Strategy page shows of a close that did not go through.
fn shown(r: &StopOutcome) -> String {
    assert!(!r.ok, "{r:?}");
    r.page_error.clone().or(r.error.clone()).unwrap()
}

/// The old side is closed and the new one cannot be yet: the trader reads
/// that an order went out, so that nobody sells the same shares again at the
/// broker.
#[tokio::test]
async fn close_leg_says_that_it_closed_the_old_side_while_the_new_entry_works() {
    for after in [
        After::ExitRefusedEntryResting,
        After::ExitRefusedEntryPartFilled,
    ] {
        let (f, n) = Flip::after(after).await;
        let r = f.close_leg().await;
        assert_eq!(f.sent(n), vec!["SELL 10 exit_leg_manual"], "{after:?}");
        let said = shown(&r);
        assert!(
            said.starts_with("SELL 10 RELIANCE was sent to close the old side of leg 1. "),
            "{after:?}: {said}"
        );
        assert!(
            said.contains("The new entry has not filled in full yet"),
            "{said}"
        );
        assert!(!said.contains("refused"), "{after:?}: {said}");
        // The words of `/api/v1` stay the web's.
        let api = r.error.unwrap();
        assert!(api.starts_with("Exit refused: The entry for this"), "{api}");
        // Asked again it sends nothing more for the old side.
        shown(&f.close_leg().await);
        assert_eq!(f.sent(n).len(), 1, "{after:?}");
        f.check(&format!("{after:?}"));
    }
}

/// Both sides are held and the broker takes only one of the two exits.
#[tokio::test]
async fn close_leg_says_which_side_the_broker_refused_to_close() {
    let (f, n) = Flip::after(After::ExitRefusedEntryFilled).await;
    // The new side's exit is sent first.
    f.t.gw.reject_next("No margin");
    let said = shown(&f.close_leg().await);
    assert_eq!(
        said,
        "SELL 10 RELIANCE was sent to close the old side of leg 1. The exit of the new side was refused (No margin), so that side is still open."
    );
    assert_eq!(f.sent(n).len(), 2);
    f.check("one side refused");

    // Neither is taken: nothing was sent that could be missed.
    let (f, _) = Flip::after(After::ExitRefusedEntryFilled).await;
    f.t.gw.reject_next("No margin");
    f.t.gw.reject_next("No margin");
    let said = shown(&f.close_leg().await);
    assert_eq!(said, "Exit refused: No margin; No margin");
}

/// An exit without an answer stops every other exit of its position, and
/// Close leg says so instead of calling the leg managed.
#[tokio::test]
async fn a_close_without_an_answer_says_that_no_stop_goes_out() {
    let f = Flip::start(json!([signal_leg(1, "RELIANCE", "both")]), json!({})).await;
    f.t.gw.uncertain_next(None);
    let r = f.close_leg().await;
    for said in [shown(&r), r.error.clone().unwrap()] {
        assert!(said.contains("the broker did not confirm it"), "{said}");
        assert!(said.contains(NO_STOP), "{said}");
        assert!(!said.contains("managed"), "{said}");
    }
    let n = f.count();
    f.price(979.0).await;
    assert!(f.sent(n).is_empty(), "as it says");

    // One of two sides without an answer: which one, and what of the other.
    let (f, n) = Flip::after(After::ExitRefusedEntryFilled).await;
    f.t.gw.uncertain_next(None);
    let said = shown(&f.close_leg().await);
    for part in [
        "SELL 10 RELIANCE was sent to close the old side of leg 1.",
        "BUY 10 RELIANCE was sent to close the new side of leg 1, but the broker did not confirm it.",
        NO_STOP,
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    assert_eq!(f.sent(n).len(), 2);
    f.check("one side without an answer");
}

/// The event of a refused exit names the way out, and that way does what it
/// says: Close leg takes the new side along where there is one, and the
/// alert does not.
#[tokio::test]
async fn a_refused_exit_of_the_old_side_names_a_way_out_that_closes_only_what_it_says() {
    const ALONE: &str = "Use Close leg to close it now.";
    const BESIDE: &str =
        "A long_exit alert closes it alone; Close leg closes the new side too, if that has filled.";
    for after in STATES {
        let (f, n) = Flip::after(after).await;
        let said = f.messages("flip_outgoing_exit_rejected").remove(0);
        // Refused while the new entry was working or filled, or after it had
        // ended.
        let way = match after {
            After::EntryThenExit => ALONE,
            _ => BESIDE,
        };
        assert!(said.ends_with(way), "{after:?}: {said}");
        f.close_leg().await;
        let mut both = after.exits("exit_leg_manual");
        if after == After::ExitRefusedEntryPartFilled {
            // It has not filled as a whole, so it cannot be closed yet.
            both.retain(|x| x.starts_with("SELL"));
        }
        assert_eq!(f.sent(n), both, "{after:?}");
        f.check(&format!("{after:?}"));

        let (f, n) = Flip::after(after).await;
        assert!(f.alert("long_exit").await.acted(), "{after:?}");
        let old = format!("SELL {} exit_signal", after.held().0);
        assert_eq!(f.sent(n), vec![old], "{after:?}");
        f.check(&format!("{after:?}"));
    }
}
