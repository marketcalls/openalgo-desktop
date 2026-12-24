//! "Not placed" while the request of an approved order is still on its way.
//! The order is held after 20 seconds and its request may take 30, so it can
//! arrive at the broker after the trader's word; the run would then trade
//! again beside it.

use super::approvals::{held_row, placed, setup_live};
use super::*;
use openalgo_desktop_lib::brokers::mock::{AfterSend, PlaceGate};
use openalgo_desktop_lib::services::order_reconciler::{
    ABSENT_READS, ABSENT_SPAN_SECS, STILL_ON_ITS_WAY,
};

impl T {
    /// The order book is read without the order until it is held.
    async fn hold(&self) {
        for _ in 0..=ABSENT_READS {
            let span = chrono::Duration::seconds(ABSENT_SPAN_SECS);
            self.h.clock.advance(span);
            self.h.ctx.reconciler.pass().await;
        }
        assert_eq!(self.h.ctx.reconciler.held_orders().len(), 1);
    }

    /// The trader marks the order of this row as not placed.
    async fn not_placed(&self, row: i64) -> (StatusCode, String) {
        let marked = json!({"owner": "openscript", "id": row.to_string()});
        let path = "/health/api/held-orders/not-placed";
        let (s, v) = self.call(Method::POST, path, Some(marked)).await;
        (s, v["message"].as_str().unwrap_or_default().to_string())
    }
}

#[tokio::test]
async fn not_placed_is_refused_until_the_approved_order_is_answered() {
    for lost in [true, false] {
        let (t, mock) = setup_live(true).await;
        t.h.ctx.reconciler.stop();
        let id = t.deploy("SBIN").await;
        t.start(&id).await;
        t.buy(&id, 1, 3).await;
        let (row, _, _, pending) = held_row(&t);
        let runner = t.h.ctx.trading.runner.clone();
        let gate = Arc::new(PlaceGate::default());
        *mock.place_gate.lock() = Some(gate.clone());
        if lost {
            let dropped = (AfterSend::Dropped, "open");
            mock.after_send.lock().push_back(dropped);
        }
        let path = format!("/action-center/approve/{}", pending.unwrap());
        let approve = t.call(Method::POST, &path, Some(json!({})));
        let meanwhile = async {
            gate.entered.notified().await;
            runner.pump_once(&id).await;
            assert_eq!(t.row_status(row).0, "unconfirmed");
            t.hold().await;
            let (s, told) = t.not_placed(row).await;
            assert_eq!((s, &*told), (StatusCode::BAD_REQUEST, STILL_ON_ITS_WAY));
            assert_eq!(t.row_status(row).0, "unconfirmed", "nothing was changed");
            gate.release.notify_one();
        };
        tokio::join!(approve, meanwhile);
        assert_eq!(placed(&mock).len(), 1);
        // The broker's order book shows nothing, whatever the answer was.
        *mock.order_book.lock() = Some(Ok(Vec::new()));
        let (s, told) = t.not_placed(row).await;
        if lost {
            assert_eq!(s, StatusCode::OK, "{told}");
            assert_eq!(t.row_status(row).0, "rejected");
            continue;
        }
        // Accepted, and the run has not taken the number over yet.
        assert_eq!(s, StatusCode::BAD_REQUEST);
        assert!(
            told.contains("accepted this order as order MOCK-1"),
            "{told}"
        );
        assert_eq!(t.row_status(row).0, "unconfirmed");
        runner.pump_once(&id).await;
        assert_eq!(t.row_status(row).1.as_deref(), Some("MOCK-1"));
        assert!(t.h.ctx.reconciler.held_orders().is_empty(), "followed now");
    }
}
