//! Close All on the Positions page, and `closeposition` of an API client, at
//! Samco while the scalping terminal has a stop on one of the positions: each
//! is closed on its own (`order_service::close_all`). What Samco lists only
//! as carried over is closed too, and a size that is not certain is said, also
//! of a position without a stop.

use super::*;

const PUT: &str = "NIFTY28OCT2624600PE";
/// The put of the list, short.
const SHORT: i32 = -75;

/// One of Samco's lists: how much of the call and of the put is in it, each
/// left out when it is none.
fn list(rows: [Option<i32>; 2]) -> String {
    let row = |(kind, quantity): (&str, i32)| {
        let side = if quantity < 0 { "SELL" } else { "BUY" };
        let row = option_row("NRML", side, quantity.unsigned_abs());
        let row: Value = serde_json::from_str(&row.replace("24600CE", kind)).unwrap();
        row["positionDetails"][0].clone()
    };
    let named = ["24600CE", "24600PE"].into_iter().zip(rows);
    let rows: Vec<Value> = named.filter_map(|(k, q)| Some(row((k, q?)))).collect();
    json!({"status": "Success", "positionDetails": rows}).to_string()
}

impl App {
    /// Closes everything: whether that is told as done, and the message.
    async fn closes_all(&self, by_api: bool) -> (bool, String) {
        let v = if by_api {
            let body = json!({"strategy": "t"});
            self.post("/api/v1/closeposition", body).await.1
        } else {
            self.page("/close_all_positions", json!({})).await
        };
        let said = v["message"].as_str().unwrap_or_default();
        (v["status"] == "success", said.to_string())
    }

    /// The contract, side and size of each order sent, in a fixed order.
    fn squared_off(&self) -> Vec<(String, i64)> {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let sent = self.fake.bodies_to(self.place);
        let each = sent.iter().map(|o| {
            let quantity: i64 = text(&o["quantity"]).parse().unwrap();
            let sells = o["transactionType"] == "SELL";
            (
                text(&o["symbolName"]),
                if sells { -quantity } else { quantity },
            )
        });
        let mut sent: Vec<_> = each.collect();
        sent.sort();
        sent
    }
}

/// What the lists show of the call, which has a stop, and of the put, which
/// has none; what is sent, and what the trader is told when that is not all.
struct Case {
    day: [Option<i32>; 2],
    net: [Option<i32>; 2],
    sent: &'static [(&'static str, i64)],
    said: &'static [&'static str],
}

const SOLD_CALL: (&str, i64) = ("NIFTY26OCT24600CE", -75);
const SOLD_PUT: (&str, i64) = ("NIFTY26OCT24600PE", -75);
const DONE: &[&str] = &[];

const CASES: [Case; 6] = [
    // Carried over, so today's list leaves it out: it said that everything
    // was squared off and sent nothing for it.
    Case {
        day: [None, None],
        net: [Some(75), None],
        sent: &[SOLD_CALL],
        said: DONE,
    },
    Case {
        day: [Some(75), None],
        net: [Some(75), Some(75)],
        sent: &[SOLD_CALL, SOLD_PUT],
        said: DONE,
    },
    // Two sizes: the smaller one is sent, and more may be open.
    Case {
        day: [Some(75), None],
        net: [Some(150), None],
        sent: &[SOLD_CALL],
        said: &[CALL, "75 was sent", "may still be open", "Samco's app"],
    },
    Case {
        day: [Some(75), Some(75)],
        net: [Some(75), Some(150)],
        sent: &[SOLD_CALL, SOLD_PUT],
        said: &[PUT, "75 was sent", "may still be open", "Samco's app"],
    },
    // Two sides: it was bought back by today's list.
    Case {
        day: [Some(75), Some(SHORT)],
        net: [Some(75), Some(75)],
        sent: &[SOLD_CALL],
        said: &[PUT, "nothing was sent for it", "Samco's app"],
    },
    Case {
        day: [Some(75), Some(75)],
        net: [Some(75), Some(75)],
        sent: &[SOLD_CALL, SOLD_PUT],
        said: DONE,
    },
];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn close_all_at_samco_beside_a_stop_goes_by_both_lists() {
    let mut wrong = Vec::new();
    for case in &CASES {
        for by_api in [false, true] {
            let app = with_a_stop((200, &list(case.net))).await;
            app.fake.route(DAY, 200, &list(case.day));
            let (done, said) = app.closes_all(by_api).await;
            let sent = app.squared_off();
            let wanted: Vec<_> = case.sent.iter().map(|(s, q)| (s.to_string(), *q)).collect();
            let told = done == case.said.is_empty() && case.said.iter().all(|w| said.contains(w));
            if !told || sent != wanted {
                let lists = (case.day, case.net);
                wrong.push(format!("{lists:?}: done {done}, {said}, sent {sent:?}"));
            }
            app.shutdown().await;
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The list of what was carried over is not read: what today's list has is
/// closed, and the answer says that positions were not returned, in one
/// sentence for all the exchanges.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn close_all_at_samco_says_when_a_list_was_not_read() {
    for by_api in [false, true] {
        let app = with_a_stop((500, "oops")).await;
        app.fake.route(DAY, 200, &list([Some(75), Some(75)]));
        let (done, said) = app.closes_all(by_api).await;
        assert!(!done, "{said}");
        assert_eq!(said.matches("did not return").count(), 1, "{said}");
        let sent = [SOLD_CALL, SOLD_PUT].map(|(s, q)| (s.to_string(), q));
        assert_eq!(app.squared_off(), sent, "{said}");
        app.shutdown().await;
    }
}

/// The app at Samco with a stop on the call; `carried` is the answer for the
/// positions carried over.
async fn with_a_stop(carried: (u16, &str)) -> App {
    let app = samco_app(carried).await;
    let listed = vec![sbin(), option("CE"), option("PE")];
    app.ctx.load_symbol_cache(listed);
    app.protects("BUY", 75, 95.0).await;
    app
}
