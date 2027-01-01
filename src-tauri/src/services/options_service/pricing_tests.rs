//! What an option is priced against: the checked forward of the chain and
//! of the synthetic future (openalgo#2765), and on a no-spot exchange the
//! future of the option's own contract month (openalgo#2767). Every number
//! is worked by hand from put-call parity.

use super::*;
use crate::brokers::mock::{MockBroker, MockCall};
use crate::brokers::{Broker, BrokerRegistry};
use crate::state::testing::{build, TestCtx};
use std::sync::Arc;

/// Monday 5 October 2026, 10:00 IST.
fn monday() -> DateTime<Utc> {
    Kolkata
        .with_ymd_and_hms(2026, 10, 5, 10, 0, 0)
        .single()
        .unwrap()
        .with_timezone(&Utc)
}

fn contract(symbol: &str, exchange: &str, expiry: &str, strike: f64, kind: &str) -> SymToken {
    SymToken {
        symbol: symbol.into(),
        brsymbol: symbol.into(),
        name: String::new(),
        exchange: exchange.into(),
        brexchange: exchange.into(),
        token: format!("{exchange}:{symbol}"),
        expiry: expiry.into(),
        strike,
        lot_size: 75,
        instrument_type: kind.into(),
        tick_size: 0.05,
    }
}

fn quote(symbol: &str, exchange: &str, ltp: f64) -> Quote {
    Quote {
        symbol: symbol.into(),
        exchange: exchange.into(),
        ltp,
        close: ltp,
        ..Default::default()
    }
}

struct H {
    t: TestCtx,
    mock: Arc<MockBroker>,
}

impl H {
    fn new(rows: Vec<SymToken>) -> Self {
        Self::at(rows, monday())
    }

    /// Signed in to the broker at `now`, so the session is live then.
    fn at(rows: Vec<SymToken>, now: DateTime<Utc>) -> Self {
        let mock = Arc::new(MockBroker::new("zerodha"));
        let t = build(
            BrokerRegistry::with(vec![mock.clone() as Arc<dyn Broker>]),
            now,
        );
        t.ctx.load_symbol_cache(rows);
        t.ctx.set_broker_session(Some(crate::state::BrokerSession {
            broker_id: "zerodha".into(),
            auth_token: crate::security::Secret::new("t"),
            feed_token: None,
            user_id: "AB1".into(),
            user_name: None,
            authenticated_at: now,
        }));
        H { t, mock }
    }

    fn ctx(&self) -> &AppState {
        &self.t.ctx
    }

    fn price(&self, symbol: &str, exchange: &str, ltp: f64) {
        self.mock.set_quote(quote(symbol, exchange, ltp));
    }

    fn multiquotes(&self) -> usize {
        self.mock
            .calls()
            .iter()
            .filter(|c| matches!(c, MockCall::MultiQuotes(_)))
            .count()
    }
}

const NIFTY_STRIKES: [f64; 5] = [23_800.0, 23_900.0, 24_000.0, 24_100.0, 24_200.0];

/// NIFTY 30OCT26 with spot 24000 and every strike priced on a forward of
/// 24030 (call = max(F-K, 0) + 100, put = max(K-F, 0) + 100), so each
/// pair's parity forward is 24030.
fn nifty() -> H {
    let mut rows = vec![contract("NIFTY", "NSE_INDEX", "", 0.0, "INDEX")];
    for k in NIFTY_STRIKES {
        for t in ["CE", "PE"] {
            rows.push(contract(
                &format!("NIFTY30OCT26{}{t}", k as i64),
                "NFO",
                "30-OCT-26",
                k,
                t,
            ));
        }
    }
    let h = H::new(rows);
    h.price("NIFTY", "NSE_INDEX", 24_000.0);
    for k in NIFTY_STRIKES {
        let k_ = k as i64;
        h.price(
            &format!("NIFTY30OCT26{k_}CE"),
            "NFO",
            (24_030.0 - k).max(0.0) + 100.0,
        );
        h.price(
            &format!("NIFTY30OCT26{k_}PE"),
            "NFO",
            (k - 24_030.0).max(0.0) + 100.0,
        );
    }
    h
}

#[tokio::test]
async fn the_chain_outvotes_a_bad_atm_pair_and_says_so() {
    let h = nifty();
    // A stale ATM put 960 too high says 23070, 3.9% under spot; the four
    // strikes around it all say 24030.
    h.price("NIFTY30OCT2624000PE", "NFO", 130.0 + 960.0);
    let a = option_chain_answer(
        h.ctx(),
        "NIFTY",
        "NSE_INDEX",
        "30OCT26",
        Some(2),
        true,
        None,
    )
    .await
    .unwrap();
    assert_eq!(a.body["atm_strike"], json!(24000.0));
    assert_eq!(a.body["forward_price"], json!(24030.0));
    assert_eq!(a.body["forward_source"], "strikes_around_atm");
}

/// The public answer has the web's zeros for what the broker did not send; a
/// reader in this process that asks for the gaps has null there instead, and
/// only there.
#[tokio::test]
async fn a_gap_is_a_zero_in_public_and_null_for_a_reader_that_asks() {
    let h = nifty();
    let unquoted = "NFO:NIFTY30OCT2624100PE";
    h.mock.quotes.lock().remove(unquoted);
    let mut a = option_chain_answer(
        h.ctx(),
        "NIFTY",
        "NSE_INDEX",
        "30OCT26",
        Some(1),
        false,
        None,
    )
    .await
    .unwrap();
    a.oi_missing.insert("NIFTY30OCT2624000CE".into());
    let public = a.body.clone();
    assert_eq!(public["chain"][1]["ce"]["oi"], 0);
    assert_eq!(public["chain"][2]["pe"]["oi"], 0);
    assert_eq!(public["chain"][2]["pe"]["ltp"], 0);

    let own = a.with_gaps();
    let quoted = &own["chain"][1]["ce"];
    assert_eq!(quoted["oi"], Value::Null);
    assert_eq!(quoted["ltp"], 130);
    let unread = &own["chain"][2]["pe"];
    for field in ["ltp", "bid", "ask", "prev_close", "volume", "oi"] {
        assert_eq!(unread[field], Value::Null, "{}", field);
    }
    assert_eq!(unread["symbol"], "NIFTY30OCT2624100PE");
    assert_eq!(unread["lotsize"], public["chain"][2]["pe"]["lotsize"]);
    assert_eq!(own["chain"][0], public["chain"][0]);
    assert_eq!(own["underlying_ltp"], public["underlying_ltp"]);
}

#[tokio::test]
async fn the_chain_names_no_forward_source_without_greeks() {
    let h = nifty();
    let a = option_chain_answer(
        h.ctx(),
        "NIFTY",
        "NSE_INDEX",
        "30OCT26",
        Some(2),
        false,
        None,
    )
    .await
    .unwrap();
    assert_eq!(a.body["forward_price"], Value::Null);
    assert_eq!(a.body["forward_source"], Value::Null);
    let g = option_chain_answer(
        h.ctx(),
        "NIFTY",
        "NSE_INDEX",
        "30OCT26",
        Some(2),
        true,
        None,
    )
    .await
    .unwrap();
    assert_eq!(g.body["forward_source"], "atm_pair");
}

#[tokio::test]
async fn a_synthetic_future_the_underlying_confirms_costs_one_quote() {
    let h = nifty();
    let r = synthetic_future(h.ctx(), "NIFTY", "NSE_INDEX", "30OCT26").await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["synthetic_future_price"], json!(24030.0));
    assert_eq!(r.body["forward_source"], "atm_pair");
    assert_eq!(h.multiquotes(), 1, "the strikes around it are not quoted");
}

#[tokio::test]
async fn a_bad_atm_pair_is_replaced_by_the_strikes_around_it() {
    let h = nifty();
    h.price("NIFTY30OCT2624000PE", "NFO", 130.0 + 960.0);
    let r = synthetic_future(h.ctx(), "NIFTY", "NSE_INDEX", "30OCT26").await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["synthetic_future_price"], json!(24030.0));
    assert_eq!(r.body["forward_source"], "strikes_around_atm");
    assert_eq!(h.multiquotes(), 2);
}

#[tokio::test]
async fn an_unpriced_atm_pair_with_no_forward_around_it_is_a_404_carrying_the_underlying() {
    let h = nifty();
    // An untraded ATM put, and only one priced strike around it.
    h.price("NIFTY30OCT2624000PE", "NFO", 0.0);
    for k in ["23800", "23900", "24100"] {
        h.price(&format!("NIFTY30OCT26{k}PE"), "NFO", 0.0);
    }
    let r = synthetic_future(h.ctx(), "NIFTY", "NSE_INDEX", "30OCT26").await;
    assert_eq!(r.status, 404, "{}", r.body);
    assert_eq!(r.body["status"], "error");
    assert_eq!(r.body["underlying_ltp"].as_f64(), Some(24000.0));
    assert_eq!(
        r.body["message"],
        "The ATM call or put of NIFTY 30OCT26 has no traded price and the strikes around it give no forward the underlying price supports, so its synthetic future cannot be worked out. Use the listed future's price for this expiry."
    );
}

/// CRUDEOIL on MCX: the October future at 9522, the November one at 9300,
/// and 17NOV26 options on strikes 9200 to 9600, priced on 9300. MCX lists
/// no spot, so a quote for the bare product fails.
fn crude() -> H {
    let mut rows = vec![
        // Expired before Monday 5 October: never a reference.
        contract("CRUDEOIL18SEP26FUT", "MCX", "18-SEP-26", 0.0, "FUT"),
        contract("CRUDEOIL19OCT26FUT", "MCX", "19-OCT-26", 0.0, "FUT"),
        contract("CRUDEOIL19NOV26FUT", "MCX", "19-NOV-26", 0.0, "FUT"),
    ];
    for k in [9_200.0_f64, 9_300.0, 9_400.0, 9_500.0, 9_600.0] {
        for t in ["CE", "PE"] {
            rows.push(contract(
                &format!("CRUDEOIL17NOV26{}{t}", k as i64),
                "MCX",
                "17-NOV-26",
                k,
                t,
            ));
        }
    }
    let h = H::new(rows);
    h.price("CRUDEOIL18SEP26FUT", "MCX", 9_900.0);
    h.price("CRUDEOIL19OCT26FUT", "MCX", 9_522.0);
    h.price("CRUDEOIL19NOV26FUT", "MCX", 9_300.0);
    for k in [9_200.0_f64, 9_300.0, 9_400.0, 9_500.0, 9_600.0] {
        let k_ = k as i64;
        h.price(
            &format!("CRUDEOIL17NOV26{k_}CE"),
            "MCX",
            (9_300.0 - k).max(0.0) + 150.0,
        );
        h.price(
            &format!("CRUDEOIL17NOV26{k_}PE"),
            "MCX",
            (k - 9_300.0).max(0.0) + 150.0,
        );
    }
    h
}

#[tokio::test]
async fn an_mcx_chain_is_priced_against_its_own_contract_months_future() {
    let h = crude();
    let a = option_chain_answer(h.ctx(), "CRUDEOIL", "MCX", "17NOV26", Some(2), false, None)
        .await
        .unwrap();
    assert_eq!(a.body["underlying_symbol"], "CRUDEOIL19NOV26FUT");
    assert_eq!(a.body["underlying_ltp"], json!(9300));
    assert_eq!(a.body["atm_strike"], json!(9300.0));
}

#[tokio::test]
async fn an_mcx_atm_strike_is_found_from_its_own_future() {
    let h = crude();
    let req = json!({"underlying": "CRUDEOIL", "exchange": "MCX", "expiry_date": "17NOV26",
        "offset": "ATM", "option_type": "CE"});
    let r = option_symbol(h.ctx(), &req).await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["symbol"], "CRUDEOIL17NOV269300CE");
    assert_eq!(r.body["underlying_ltp"], json!(9300));
}

#[tokio::test]
async fn no_future_outliving_the_option_is_a_refusal_not_a_guess() {
    let h = crude();
    let a = option_chain_answer(h.ctx(), "CRUDEOIL", "MCX", "15JAN27", Some(2), false, None)
        .await
        .unwrap_err();
    assert_eq!(a.status, 404);
    assert_eq!(
        a.message(),
        "No CRUDEOIL futures contract on MCX expires on or after 15JAN27, so there is no contract to price a 15JAN27 option against. Check the expiry, or re-download the master contract."
    );
}

#[tokio::test]
async fn the_scalping_ladder_on_mcx_reads_its_expirys_own_future() {
    let h = crude();
    let r =
        crate::scalping::service::strikes(h.ctx(), "CRUDEOIL", "MCX", "17NOV26", Some("2"), false)
            .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["underlying_symbol"], "CRUDEOIL19NOV26FUT");
    assert_eq!(r.body["atm_strike"], json!(9300.0));
    let none =
        crate::scalping::service::strikes(h.ctx(), "CRUDEOIL", "MCX", "15JAN27", None, false).await;
    assert_eq!(none.status, 400);
    assert!(none
        .message()
        .starts_with("No CRUDEOIL futures contract on MCX expires on or after 15JAN27"));
}

#[test]
fn the_contract_month_is_the_first_future_on_or_after_the_option() {
    let rows = vec![
        contract("GOLD05AUG26FUT", "MCX", "05-AUG-26", 0.0, "FUT"),
        contract("GOLD05OCT26FUT", "MCX", "05-OCT-26", 0.0, "FUT"),
        contract("GOLD04DEC26FUT", "MCX", "04-DEC-26", 0.0, "FUT"),
    ];
    let today = NaiveDate::from_ymd_opt(2026, 8, 6).unwrap();
    let pick = |e: &str| futures::option_contract_future(&rows, "GOLD", "MCX", e, today);
    // GOLD lists an option every month on a future every other month.
    assert_eq!(pick("31AUG26").as_deref(), Some("GOLD05OCT26FUT"));
    assert_eq!(pick("25SEP26").as_deref(), Some("GOLD05OCT26FUT"));
    // A future expiring the same day as the option is its own.
    assert_eq!(pick("05OCT26").as_deref(), Some("GOLD05OCT26FUT"));
    assert_eq!(pick("30OCT26").as_deref(), Some("GOLD04DEC26FUT"));
    // Nothing outlives it, or the expiry is not a date: no guess.
    assert_eq!(pick("29DEC26"), None);
    assert_eq!(pick("notadate"), None);
    // The near month ignores expired contracts.
    assert_eq!(
        futures::near_future(&rows, "GOLD", "MCX", today).as_deref(),
        Some("GOLD05OCT26FUT")
    );
}

#[tokio::test]
async fn greeks_on_mcx_price_off_the_options_own_future_when_no_forward_can_be_had() {
    let h = crude();
    // The ATM pair and three of the four strikes around it untraded.
    for k in ["9200", "9300", "9400", "9500"] {
        h.price(&format!("CRUDEOIL17NOV26{k}PE"), "MCX", 0.0);
    }
    h.price("CRUDEOIL17NOV269400CE", "MCX", 80.0);
    let req = json!({"symbol": "CRUDEOIL17NOV269400CE", "exchange": "MCX"});
    let r = option_greeks(h.ctx(), &req).await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["spot_price"], json!(9300.0));
}

/// Web test_vol_surface_forward.py (openalgo#2767, #2769): each expiry of
/// the surface reads its own contract month's future and its own forward;
/// an expiry no future outlives is left out and named, not priced against
/// another month. Off the October future (9522) the ATM strike would be
/// 9500, whose pair the underlying does not vouch for.
#[tokio::test]
async fn the_vol_surface_prices_each_expiry_off_its_own_future_and_names_what_it_leaves_out() {
    let h = crude();
    let expiries = ["17NOV26".to_string(), "17DEC26".to_string()];
    let r =
        crate::services::vol_surface_service::vol_surface(h.ctx(), "CRUDEOIL", "MCX", &expiries, 2)
            .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let d = &r.body["data"];
    assert_eq!(d["underlying_ltp"].as_f64(), Some(9300.0), "{}", r.body);
    assert_eq!(d["atm_strike"].as_f64(), Some(9300.0));
    assert_eq!(d["expiries"].as_array().map(Vec::len), Some(1));
    assert_eq!(d["expiries"][0]["forward_price"].as_f64(), Some(9300.0));
    assert_eq!(d["expiries"][0]["forward_source"], "atm_pair");
    assert_eq!(
        r.body["message"],
        "The surface leaves out 17DEC26 (no CRUDEOIL futures contract expires on or after it)."
    );
}

/// Web test_option_contract_month.py (openalgo#2767): a multi-order with
/// legs on two MCX expiries, placed end to end. Each ATM leg lands on its
/// own future's ATM (9300 for November, 9250 for December). One price
/// shared by both legs would put the December call on 9300, and the bare
/// product, which this broker answers with the near month's 9522, on 9500.
#[tokio::test]
async fn an_mcx_multi_order_prices_each_leg_off_its_own_contract_months_future() {
    let mut rows = vec![
        contract("CRUDEOIL19OCT26FUT", "MCX", "19-OCT-26", 0.0, "FUT"),
        contract("CRUDEOIL19NOV26FUT", "MCX", "19-NOV-26", 0.0, "FUT"),
        contract("CRUDEOIL17DEC26FUT", "MCX", "17-DEC-26", 0.0, "FUT"),
    ];
    for (code, master, low, step) in [
        ("17NOV26", "17-NOV-26", 9_100, 100),
        ("16DEC26", "16-DEC-26", 9_150, 50),
    ] {
        for k in (low..=low + 400).step_by(step) {
            for t in ["CE", "PE"] {
                rows.push(contract(
                    &format!("CRUDEOIL{code}{k}{t}"),
                    "MCX",
                    master,
                    f64::from(k),
                    t,
                ));
            }
        }
    }
    let h = H::new(rows);
    h.price("CRUDEOIL", "MCX", 9_522.0);
    h.price("CRUDEOIL19OCT26FUT", "MCX", 9_522.0);
    h.price("CRUDEOIL19NOV26FUT", "MCX", 9_300.0);
    h.price("CRUDEOIL17DEC26FUT", "MCX", 9_250.0);
    let req = json!({"strategy": "t", "underlying": "CRUDEOIL", "exchange": "MCX", "legs": [
        {"offset": "ATM", "option_type": "CE", "action": "BUY", "quantity": 75,
         "expiry_date": "17NOV26", "product": "NRML"},
        {"offset": "ATM", "option_type": "CE", "action": "BUY", "quantity": 75,
         "expiry_date": "16DEC26", "product": "NRML"}]});
    // An account with an API key (Auto): with no key the order mode is
    // unknown and every order is refused with 503 (openalgo#2702).
    crate::services::apikey_service::ApiKeyService::regenerate(h.ctx(), "trader").unwrap();
    let r = crate::services::options_order_service::options_multi_order(
        h.ctx(),
        &req,
        crate::services::order_service::Route::API,
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let symbols: Vec<&str> = r.body["results"]
        .as_array()
        .map(|a| a.iter().filter_map(|l| l["symbol"].as_str()).collect())
        .unwrap_or_default();
    assert_eq!(
        symbols,
        ["CRUDEOIL17NOV269300CE", "CRUDEOIL16DEC269250CE"],
        "{}",
        r.body
    );
}

/// RELIANCE 29DEC26 at 15:35 IST on its expiry day (web
/// `test_option_chain_after_the_cutoff_judges_moneyness_against_the_checked_forward`,
/// openalgo#2766): the legs trade at their intrinsic value against a
/// settlement of about 1312, the ATM pair still holds a stale call of 50
/// (1349.95) and the underlying reads 1300. The four strikes around the
/// ATM one say 1311.95 or 1312.05, so the forward is 1312.
fn reliance_on_expiry_day() -> H {
    let premiums = [
        (1260.0, 52.0, 0.05),
        (1280.0, 32.0, 0.05),
        (1300.0, 50.0, 0.05),
        (1320.0, 0.05, 8.0),
        (1340.0, 0.05, 28.0),
    ];
    let mut rows = vec![contract("RELIANCE", "NSE", "", 0.0, "EQ")];
    for (k, _, _) in premiums {
        for t in ["CE", "PE"] {
            rows.push(contract(
                &format!("RELIANCE29DEC26{}{t}", k as i64),
                "NFO",
                "29-DEC-26",
                k,
                t,
            ));
        }
    }
    let expiry_day = Kolkata
        .with_ymd_and_hms(2026, 12, 29, 15, 35, 0)
        .single()
        .unwrap()
        .with_timezone(&Utc);
    let h = H::at(rows, expiry_day);
    h.price("RELIANCE", "NSE", 1300.0);
    for (k, ce, pe) in premiums {
        let k_ = k as i64;
        h.price(&format!("RELIANCE29DEC26{k_}CE"), "NFO", ce);
        h.price(&format!("RELIANCE29DEC26{k_}PE"), "NFO", pe);
    }
    h
}

async fn reliance_chain(h: &H) -> ChainAnswer {
    option_chain_answer(h.ctx(), "RELIANCE", "NSE", "29DEC26", Some(2), true, None)
        .await
        .unwrap()
}

/// From the cut-off to the session close a stock chain carries each leg's
/// settled Greeks: delta 1 (call) or -1 (put) in the money against the
/// checked forward, 0 out of it, gamma, theta and vega 0, and no IV. Once
/// the session has closed the legs carry no Greeks at all.
#[tokio::test]
async fn a_stock_chain_after_the_cutoff_carries_its_settled_greeks() {
    let h = reliance_on_expiry_day();
    let a = reliance_chain(&h).await;
    assert_eq!(a.body["forward_price"], json!(1312.0), "{}", a.body);
    assert_eq!(a.body["forward_source"], "strikes_around_atm");
    let rows = a.body["chain"].as_array().cloned().unwrap_or_default();
    let deltas: Vec<(f64, Value, Value)> = rows
        .iter()
        .map(|r| {
            let k = r["strike"].as_f64().unwrap_or(f64::NAN);
            (k, r["ce"]["delta"].clone(), r["pe"]["delta"].clone())
        })
        .collect();
    assert_eq!(
        deltas,
        [
            (1260.0, json!(1.0), json!(0.0)),
            (1280.0, json!(1.0), json!(0.0)),
            (1300.0, json!(1.0), json!(0.0)),
            (1320.0, json!(0.0), json!(-1.0)),
            (1340.0, json!(0.0), json!(-1.0)),
        ]
    );
    let itm_call = &rows[2]["ce"];
    for greek in ["gamma", "theta", "vega"] {
        assert_eq!(itm_call[greek], json!(0), "{greek}: {itm_call}");
    }
    assert!(itm_call.get("implied_volatility").is_none(), "{itm_call}");

    h.t.clock.set(
        Kolkata
            .with_ymd_and_hms(2026, 12, 29, 16, 0, 0)
            .single()
            .unwrap()
            .with_timezone(&Utc),
    );
    let a = reliance_chain(&h).await;
    let rows = a.body["chain"].as_array().cloned().unwrap_or_default();
    assert!(!rows.is_empty());
    for r in &rows {
        assert!(r["ce"].get("delta").is_none(), "{r}");
        assert!(r["pe"].get("delta").is_none(), "{r}");
    }
}
