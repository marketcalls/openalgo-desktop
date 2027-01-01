//! A GTT placed before a restart fires when its price is reached, by a tick,
//! by a polling pass and by the catch-up, with nothing else in the book (web
//! test/test_sandbox_gtt_after_restart.py, openalgo#2908).

use crate::sandbox_support;

use openalgo_desktop_lib::sandbox::{GttRequest, SandboxOptions, Tick};
use rust_decimal::Decimal;
use sandbox_support::*;

/// An instrument at `last`, with a trigger on each side and, for each, the
/// price just short of it.
struct Market {
    symbol: &'static str,
    exchange: &'static str,
    product: &'static str,
    quantity: i64,
    last: &'static str,
    low: (&'static str, &'static str),
    high: (&'static str, &'static str),
}

const MARKETS: [Market; 3] = [
    Market {
        symbol: "RELIANCE",
        exchange: "NSE",
        product: "CNC",
        quantity: 10,
        last: "100",
        low: ("95", "95.05"),
        high: ("110", "109.95"),
    },
    Market {
        symbol: "NIFTY27OCT26FUT",
        exchange: "NFO",
        product: "NRML",
        quantity: 65,
        last: "100",
        low: ("95", "95.05"),
        high: ("110", "109.95"),
    },
    Market {
        symbol: COIN,
        exchange: "CRYPTO",
        product: "NRML",
        quantity: 5000,
        last: "0.09",
        low: ("0.0849", "0.08495"),
        high: ("0.0951", "0.09505"),
    },
];

#[derive(Clone, Copy, Debug)]
enum Evaluator {
    Tick,
    Poll,
    CatchUp,
}

const EVALUATORS: [Evaluator; 3] = [Evaluator::Tick, Evaluator::Poll, Evaluator::CatchUp];

impl Market {
    fn gtt(&self, two_legs: bool) -> GttRequest {
        let one = GttRequest {
            trigger_type: "SINGLE".into(),
            symbol: self.symbol.into(),
            exchange: self.exchange.into(),
            action: "BUY".into(),
            product: self.product.into(),
            quantity: self.quantity.into(),
            pricetype: "LIMIT".into(),
            price: Some(d(self.low.0)),
            triggerprice_sl: Some(d(self.low.0)),
            ..GttRequest::default()
        };
        if !two_legs {
            return one;
        }
        GttRequest {
            trigger_type: "OCO".into(),
            price: Some(d(self.last)),
            stoploss: Some(d(self.low.0)),
            triggerprice_tg: Some(d(self.high.0)),
            target: Some(d(self.high.0)),
            ..one
        }
    }

    /// Place the GTT, then close the sandbox and open it again.
    async fn placed_before_a_restart(&self, two_legs: bool) -> (Env, String) {
        let env = Env::on_disk("2026-10-05 10:00:00", SandboxOptions::default());
        env.ltp(self.symbol, self.exchange, self.last);
        let reply = env.sb.place_gtt(self.gtt(two_legs)).await.unwrap();
        let env = env.restart(SandboxOptions::default()).await;
        (env, reply.trigger_id)
    }

    /// Show the evaluator a price.
    async fn show(&self, env: &Env, by: Evaluator, ltp: &str) {
        env.ltp(self.symbol, self.exchange, ltp);
        match by {
            Evaluator::Tick => {
                let tick = Tick::new(self.symbol, self.exchange, d(ltp));
                env.sb.on_tick(tick).await.unwrap();
            }
            Evaluator::Poll => {
                env.sb.poll_once().await.unwrap();
            }
            Evaluator::CatchUp => {
                env.sb.catch_up().await.unwrap().unwrap();
            }
        }
    }

    async fn assert_bought(&self, env: &Env) {
        let row = env
            .sb
            .position_row(self.symbol, self.exchange, self.product)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.quantity, self.quantity, "{}", self.symbol);
        assert!(row.margin_blocked > Decimal::ZERO);
        assert_eq!(row.margin_blocked, env.used().await);
    }
}

/// The GTT's status, whether it holds margin, and the status of each leg.
fn state(env: &Env, trigger_id: &str) -> (String, bool, Vec<String>) {
    env.sb
        .db()
        .with_conn(|c| {
            let (status, margin): (String, String) = c.query_row(
                "SELECT gtt_status, margin_blocked FROM sandbox_gtt WHERE gtt_id = ?1",
                [trigger_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let mut legs = c.prepare(
                "SELECT leg_status FROM sandbox_gtt_legs WHERE gtt_id = ?1 ORDER BY leg_number",
            )?;
            let legs = legs
                .query_map([trigger_id], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            Ok::<_, rusqlite::Error>((status, d(&margin) > Decimal::ZERO, legs))
        })
        .unwrap()
}

fn is(status: &str, holds: bool, legs: &[&str]) -> (String, bool, Vec<String>) {
    let legs = legs.iter().map(ToString::to_string).collect();
    (status.to_string(), holds, legs)
}

/// Web test_a_single_gtt_fires_after_a_restart
#[tokio::test]
async fn a_single_gtt_fires_after_a_restart() {
    for market in &MARKETS {
        for by in EVALUATORS {
            let (env, gtt) = market.placed_before_a_restart(false).await;
            let (trigger, short_of_it) = market.low;
            market.show(&env, by, short_of_it).await;
            assert_eq!(state(&env, &gtt), is("active", true, &["pending"]));

            market.show(&env, by, trigger).await;
            let fired = is("triggered", false, &["triggered"]);
            assert_eq!(state(&env, &gtt), fired, "{} {by:?}", market.symbol);
            market.assert_bought(&env).await;
            env.shutdown().await;
        }
    }
}

/// Web test_a_two_leg_gtt_fires_one_leg_after_a_restart
#[tokio::test]
async fn a_two_leg_gtt_fires_one_leg_after_a_restart() {
    for market in &MARKETS {
        for by in EVALUATORS {
            for (first, then, legs) in [
                (market.low.0, market.high.0, ["triggered", "cancelled"]),
                (market.high.0, market.low.0, ["cancelled", "triggered"]),
            ] {
                let (env, gtt) = market.placed_before_a_restart(true).await;
                market.show(&env, by, market.low.1).await;
                market.show(&env, by, market.high.1).await;
                let waiting = is("active", true, &["pending", "pending"]);
                assert_eq!(state(&env, &gtt), waiting);

                market.show(&env, by, first).await;
                market.show(&env, by, then).await;
                let fired = is("triggered", false, &legs);
                assert_eq!(state(&env, &gtt), fired, "{} {by:?}", market.symbol);
                market.assert_bought(&env).await;
                env.shutdown().await;
            }
        }
    }
}

/// Web test_a_reset_deletes_the_users_gtts_and_legs_and_nobody_elses: one
/// left active could fire into the new account. The desktop has one account.
#[tokio::test]
async fn a_reset_deletes_the_gtts_and_their_legs() {
    let market = &MARKETS[0];
    let (env, _) = market.placed_before_a_restart(true).await;
    env.sb.reset().await.unwrap();

    let left: i64 = env
        .sb
        .db()
        .with_conn(|c| {
            let count = "SELECT (SELECT COUNT(*) FROM sandbox_gtt)
                              + (SELECT COUNT(*) FROM sandbox_gtt_legs)";
            c.query_row(count, [], |r| r.get(0))
        })
        .unwrap();
    assert_eq!(left, 0);
    for by in EVALUATORS {
        market.show(&env, by, market.low.0).await;
    }
    assert_eq!(env.used().await, Decimal::ZERO);
    assert_eq!(env.available().await, d("10000000"));
    env.shutdown().await;
}
