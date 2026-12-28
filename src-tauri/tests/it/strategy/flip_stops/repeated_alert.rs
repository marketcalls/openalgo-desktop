//! An alert that comes again after a restart, while the entry it sent the
//! first time may still become a position.

use super::*;

/// How the old long went away before the alert came again.
#[derive(Debug, Clone, Copy, PartialEq)]
enum OldSide {
    ClosedByTheFlip,
    /// The flip's exit was refused, and the old side's own stop closed it.
    ClosedByItsStop,
}

impl Flip {
    /// The alert turned the leg short, the old long is gone, and the new
    /// entry was accepted and rests, or its answer was lost. OpenAlgo was
    /// restarted on the way.
    async fn restarted_with_only_the_new_entry(answered: bool, old: OldSide) -> Flip {
        let f = Flip::start(json!([signal_leg(1, "RELIANCE", "both")]), json!({})).await;
        if answered {
            assert!(f.alert("short_entry").await.flipped);
        } else {
            f.flip_with_a_lost_entry().await;
        }
        let exit = f.last("exit_signal");
        if old == OldSide::ClosedByTheFlip {
            f.broker(&exit, "complete", 10, 1000.0).await;
            f.restart().await;
        } else {
            f.broker(&exit, "rejected", 0, 0.0).await;
            f.restart().await;
            f.price(979.0).await;
            f.fill_exits(979.0).await;
        }
        f
    }

    fn entries(&self) -> usize {
        let rows = self.t.orders(self.run);
        rows.iter().filter(|o| o.kind == "entry").count()
    }
}

/// The first entry may be at the broker, so the alert that comes again sends
/// no second one. Once it is settled the leg takes alerts as before.
#[tokio::test]
async fn an_alert_repeated_after_a_restart_does_not_send_its_entry_twice() {
    let mut wrong = vec![];
    for answered in [true, false] {
        for old in [OldSide::ClosedByTheFlip, OldSide::ClosedByItsStop] {
            let what = format!("answered {answered}, {old:?}");
            let f = Flip::restarted_with_only_the_new_entry(answered, old).await;
            let again = f.alert("short_entry").await.note;
            if again.as_deref() != Some("already_short") || f.entries() != 2 {
                wrong.push(format!("{what}: {again:?}, {} entries", f.entries()));
                continue;
            }
            let other = f.alert("long_entry").await.note;
            assert_eq!(other.as_deref(), Some("flip_pending"), "{what}");
            assert_eq!(f.entries(), 2, "{what}");
            if answered {
                f.broker(&f.last("entry"), "complete", 10, 990.0).await;
                let leg = f.t.leg(f.run, 1);
                assert_eq!((leg.position.as_str(), leg.qty), ("S", 10), "{what}");
                let n = f.count();
                f.price(1010.0).await;
                assert_eq!(f.sent(n), vec!["BUY 10 exit_sl"], "{what}");
            } else {
                f.not_placed().await;
                assert!(f.alert("short_entry").await.acted(), "{what}");
                assert_eq!(f.entries(), 3, "{what}: not placed, so sent again");
            }
            f.check(&what);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
