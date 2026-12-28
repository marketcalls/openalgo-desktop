//! What a run finds out about an order by asking (its own status reads, the
//! order reconciler's read of the book) reaches the strategy book too: the
//! order's name first, then what filled. The Positions page and the run's
//! close read their share there.

use super::*;

const MODES: [RunMode; 2] = [RunMode::Live, RunMode::Sandbox];

impl T {
    async fn start_in(&self, mode: RunMode, run: &str) {
        match mode {
            RunMode::Live => self.go_live(run).await,
            RunMode::Sandbox => assert_eq!(self.start(run).await["run"]["mode"], "sandbox"),
        }
    }

    /// What the strategy book says the deployment holds: quantity and price.
    fn share(&self, run: &str, mode: RunMode) -> Vec<(f64, f64)> {
        let book = &self.h.ctx.strategy.book;
        let (legs, _) = book.counted_legs(mode, Some(run)).unwrap();
        for leg in &legs {
            let contract = (&*leg.symbol, &*leg.exchange, &*leg.product);
            assert_eq!(contract, ("SBIN", "NSE", "MIS"));
        }
        legs.iter().map(|l| (l.quantity, l.average_price)).collect()
    }
}

#[tokio::test]
async fn a_fill_the_run_reads_back_reaches_its_share_once() {
    for mode in MODES {
        for (status, filled) in [("complete", 75), ("cancelled", 25), ("open", 25)] {
            let t = setup().await;
            t.h.ctx.reconciler.stop();
            let id = t.deploy("SBIN").await;
            t.start_in(mode, &id).await;
            t.buy(&id, 1, 75).await;
            let runner = &t.h.ctx.trading.runner;
            runner.pump_once(&id).await;
            assert!(t.share(&id, mode).is_empty(), "nothing has filled");
            let said = json!({"order_status": status, "filled_quantity": filled,
                "average_price": 100.0});
            t.fake.set_status(mode, "OID1", said);
            for _ in 0..2 {
                runner.pump_once(&id).await;
            }
            let long = [(filled as f64, 100.0)];
            assert_eq!(t.share(&id, mode), long, "{mode:?} {status}");
        }
    }
}

/// The answer to the order was lost, so the book never heard whose it was.
#[tokio::test]
async fn an_order_found_without_its_answer_is_the_runs_in_the_book() {
    for mode in MODES {
        let t = setup().await;
        t.h.ctx.reconciler.stop();
        let id = t.deploy("SBIN").await;
        t.fake.fill_at_once.store(true, Ordering::SeqCst);
        t.start_in(mode, &id).await;
        t.fake.lose_reply.store(1, Ordering::SeqCst);
        t.buy(&id, 1, 75).await;
        assert_eq!(t.row_status(1).0, "unconfirmed");
        assert!(t.share(&id, mode).is_empty());

        let owner = t.owner(&t.h.ctx.trading.runner);
        let now = t.h.ctx.now();
        let book = t.fake.snapshot(mode, now, vec![owner.clone()]).await;
        assert_eq!(owner.reconcile(mode, &book).await.unwrap(), 0);
        assert_eq!(t.row_status(1).0, "filled");
        assert_eq!(t.share(&id, mode), [(75.0, 100.0)], "{mode:?}");
    }
}
