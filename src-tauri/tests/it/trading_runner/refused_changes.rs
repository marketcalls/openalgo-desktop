//! An order behind a refused cancel or change. The broker writes that as the
//! order's own status and may leave it there after the order has ended, so a
//! run may follow it as working for good. The trader is told, once.

use super::*;

impl T {
    /// What the trader reads of the order `oid` in the run's log and in the
    /// open Health alerts.
    async fn said_of(&self, run: &str, oid: &str) -> (Vec<String>, Vec<String>) {
        let runner = &self.h.ctx.trading.runner;
        let file = runner.logs_dir().join(&runner.logs_for(run)[0]);
        let log = std::fs::read_to_string(file).unwrap_or_default();
        let refused = format!("a cancel or a change of order {oid} ");
        let lines = log.lines().map(str::to_string);
        let (_, alerts) = self.call(Method::GET, "/health/api/alerts", None).await;
        let alerts = alerts.as_array().unwrap().clone().into_iter();
        let alerts = alerts.map(|a| a["message"].as_str().unwrap().to_string());
        (
            lines.filter(|l| l.contains(&refused)).collect(),
            alerts.filter(|m| m.contains(&refused)).collect(),
        )
    }
}

#[tokio::test]
async fn an_order_behind_a_refused_cancel_is_told_once() {
    let t = setup().await;
    let id = t.deploy("SBIN").await;
    t.go_live(&id).await;
    let runner = &t.h.ctx.trading.runner;
    for intent in 1..=3 {
        t.buy(&id, intent, 75).await;
    }
    runner.pump_once(&id).await;
    assert_eq!(t.said_of(&id, "OID1").await, (vec![], vec![]));

    let live = RunMode::Live;
    let refused = json!({"change_refused": true});
    t.fake.set_status(live, "OID1", refused.clone());
    t.fake.set_status(live, "OID2", refused);
    // The third has filled behind the same word.
    let filled = json!({"change_refused": true, "order_status": "complete",
        "filled_quantity": 75, "average_price": 100.0});
    t.fake.set_status(live, "OID3", filled);
    for _ in 0..3 {
        runner.pump_once(&id).await;
    }
    for oid in ["OID1", "OID2"] {
        let (log, alerts) = t.said_of(&id, oid).await;
        assert_eq!(
            (log.len(), alerts.len()),
            (1, 1),
            "{oid}: {log:?} {alerts:?}"
        );
        assert!(log[0].ends_with(&alerts[0]), "{oid}: {log:?} {alerts:?}");
        for part in [
            "OpenScript t.oscript on SBIN: the broker refused",
            "(BUY 75 SBIN)",
            "Stop closes nothing until it ends",
            "close the position yourself. Then Pause this strategy.",
        ] {
            assert!(alerts[0].contains(part), "{part}: {alerts:?}");
        }
    }
    assert_eq!(t.said_of(&id, "OID3").await, (vec![], vec![]), "it filled");

    // Stop waits for the two, as before, and says nothing twice.
    *t.fake.cancel_mode.lock() = CancelMode::Refuse;
    let (s, v) = t.close(&id).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    let why = v["message"].as_str().unwrap();
    assert!(
        why.contains("OID1, OID2 of this strategy are still"),
        "{why}"
    );
    assert_eq!(t.fake.placed_on(live).len(), 3, "no exit");
    let (log, alerts) = t.said_of(&id, "OID1").await;
    assert_eq!((log.len(), alerts.len()), (1, 1), "{log:?} {alerts:?}");
}
