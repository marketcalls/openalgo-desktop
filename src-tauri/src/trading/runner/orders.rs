//! The order boundary between the engine and the platform (web
//! `openscript_host/openscript_runner.py`, `_route`, `_units`, `_frame_for`).
//!
//! An intent is not an order: the engine states what the strategy decided and
//! this turns it into the platform's own order call. A quantity is converted
//! once, here (units as written, lots times the master contract's lot), and a
//! quantity that does not come to a whole number is refused rather than
//! rounded, because rounding is choosing how much to trade. Every order goes
//! out for the deployment's own instrument and product and carries the
//! deployment's id as its `strategy`, which is the whole of the attribution
//! its books are filtered on.

use serde_json::{json, Value};

/// The engine's order types, as the platform's price types.
pub fn price_type(engine_type: &str) -> Option<&'static str> {
    match engine_type {
        "market" => Some("MARKET"),
        "limit" => Some("LIMIT"),
        "stop" => Some("SL-M"),
        "stopLimit" => Some("SL"),
        _ => None,
    }
}

/// The platform's word for an order, as the engine's status vocabulary.
/// A word outside it is `None`, which leaves the engine's row alone. A
/// broker's in-between states (an order the exchange has not taken yet, a
/// cancel or a change still being processed) are named as working: such an
/// order may still fill, and a Stop waits for it.
pub fn status_word(platform: &str) -> Option<&'static str> {
    match platform.trim().to_ascii_lowercase().as_str() {
        "complete" | "filled" => Some("filled"),
        "open"
        | "pending"
        | "open pending"
        | "validation pending"
        | "put order req received"
        | "after market order req received"
        | "modify pending"
        | "modify validation pending"
        | "modified"
        | "cancel pending" => Some("working"),
        "trigger pending" | "trigger_pending" => Some("triggerPending"),
        "rejected" => Some("rejected"),
        "cancelled" | "canceled" => Some("cancelled"),
        _ => None,
    }
}

/// One order a confirmed bar asked for, ready for the order path.
#[derive(Debug, Clone, PartialEq)]
pub struct Placement {
    pub intent_id: i64,
    pub tag: String,
    pub action: &'static str,
    pub quantity: i64,
    pub pricetype: &'static str,
    pub price: Option<f64>,
    pub trigger_price: Option<f64>,
}

/// What one intent becomes.
#[derive(Debug, Clone, PartialEq)]
pub enum Planned {
    Place(Placement),
    /// Withdraw this run's working orders that carry the tag.
    Cancel {
        intent_id: i64,
        tag: String,
    },
    /// Not sent; the reason goes back to the engine as a rejection.
    Refuse {
        intent_id: i64,
        reason: String,
    },
    /// A shape this runner cannot send as one piece: the whole bar is refused
    /// and the run stops, as on the web.
    Unroutable {
        intent_id: i64,
        kind: String,
    },
}

fn num(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite())
}

/// The whole units an intent's quantity comes to, or why it cannot be sent.
/// An instrument whose lot is a fraction (crypto spot) has no whole number
/// of units in a lot, so an order counted in lots is refused there, as on
/// the web.
pub fn units(qty: Option<f64>, qty_type: &str, lot: Option<f64>) -> Result<i64, String> {
    let Some(qty) = qty else {
        return Err("the order had no quantity to send".into());
    };
    let units = match qty_type {
        "units" | "" => qty,
        "lots" => match lot {
            Some(l) if l > 0.0 && l.fract() != 0.0 => {
                return Err(format!(
                    "it is sized in lots, and one lot of this instrument is {}, so a count of lots does not come to a whole number to send. Size it in units instead",
                    l
                ))
            }
            Some(l) if l > 0.0 => qty * l,
            _ => {
                return Err(
                    "it is sized in lots and the lot size of this instrument is not known. Download the master contract again"
                        .into(),
                )
            }
        },
        other => {
            return Err(format!(
                "a quantity counted in {} cannot be sent from this runner",
                other
            ))
        }
    };
    if units <= 0.0 {
        return Err("the order had no quantity to send".into());
    }
    if units.fract() != 0.0 || units > i64::MAX as f64 {
        return Err(format!(
            "a quantity of {} cannot be sent as a whole number",
            units
        ));
    }
    Ok(units as i64)
}

/// Plan one intent from the engine.
pub fn plan(intent: &Value, lot: Option<f64>) -> Planned {
    let intent_id = intent.get("intentId").and_then(Value::as_i64).unwrap_or(-1);
    let tag = intent
        .get("tag")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let kind = intent
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match kind {
        "cancel" => return Planned::Cancel { intent_id, tag },
        "place" => {}
        other => {
            return Planned::Unroutable {
                intent_id,
                kind: other.to_string(),
            }
        }
    }
    let engine_type = intent
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("market");
    let Some(pricetype) = price_type(engine_type) else {
        return Planned::Refuse {
            intent_id,
            reason: format!("the order type {} is not sent here", engine_type),
        };
    };
    let action = match intent.get("side").and_then(Value::as_str) {
        Some("buy") => "BUY",
        Some("sell") => "SELL",
        _ => {
            return Planned::Refuse {
                intent_id,
                reason: "the order had no side".into(),
            }
        }
    };
    let qty_type = intent
        .get("qtyType")
        .and_then(Value::as_str)
        .unwrap_or("units");
    let quantity = match units(num(intent, "qty"), qty_type, lot) {
        Ok(q) => q,
        Err(reason) => return Planned::Refuse { intent_id, reason },
    };
    let price = num(intent, "limit");
    let trigger = num(intent, "trigger");
    if matches!(pricetype, "LIMIT" | "SL") && price.is_none_or(|p| p <= 0.0) {
        return Planned::Refuse {
            intent_id,
            reason: "a limit order needs a price".into(),
        };
    }
    if matches!(pricetype, "SL" | "SL-M") && trigger.is_none_or(|p| p <= 0.0) {
        return Planned::Refuse {
            intent_id,
            reason: "a stop order needs a trigger price".into(),
        };
    }
    Planned::Place(Placement {
        intent_id,
        tag,
        action,
        quantity,
        pricetype,
        price,
        trigger_price: trigger,
    })
}

/// Where a deployment's orders go: its own instrument, product and tag.
#[derive(Debug, Clone, PartialEq)]
pub struct Target<'a> {
    pub strategy: &'a str,
    pub symbol: &'a str,
    pub exchange: &'a str,
    pub product: &'a str,
}

impl Target<'_> {
    /// The `/api/v1/placeorder` body for one order.
    pub fn request(&self, p: &Placement) -> Value {
        json!({
            "strategy": self.strategy,
            "symbol": self.symbol,
            "exchange": self.exchange,
            "action": p.action,
            "quantity": p.quantity,
            "product": self.product,
            "pricetype": p.pricetype,
            "price": p.price.unwrap_or(0.0),
            "trigger_price": p.trigger_price.unwrap_or(0.0),
            "disclosed_quantity": 0,
        })
    }
}

/// A run's product, as the venue names it: what the deployment saved, or
/// intraday when it saved none.
pub fn product_for(saved: &str) -> String {
    if saved.trim().is_empty() {
        "MIS".into()
    } else {
        saved.trim().to_ascii_uppercase()
    }
}

/// How much of what a run's own fills add up to a Stop may close, given what
/// the destination itself holds in that contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitCap {
    /// The run's own fills hold nothing here.
    Nothing,
    /// The destination holds nothing here (closed outside the run, or by the
    /// end-of-day square-off): an exit would open a new position.
    DestinationFlat,
    /// The destination holds the other side: an exit would add to it.
    Opposite,
    /// Close this many units, the run's own size or less when the
    /// destination holds less (`capped`).
    Close { units: i64, capped: bool },
}

/// A Stop's exit is never larger than, nor opposite to, what the
/// destination holds in the contract. `own` is the run's signed size from
/// its own fills, `actual` the destination's signed net.
pub fn exit_cap(own: i64, actual: i64) -> ExitCap {
    if own == 0 {
        return ExitCap::Nothing;
    }
    if actual == 0 {
        return ExitCap::DestinationFlat;
    }
    if actual.signum() != own.signum() {
        return ExitCap::Opposite;
    }
    let units = own.unsigned_abs().min(actual.unsigned_abs());
    ExitCap::Close {
        units: i64::try_from(units).unwrap_or(i64::MAX),
        capped: units < own.unsigned_abs(),
    }
}

/// What a run may still send while new entries wait (the order
/// reconciler repairing a gap in order facts; ARCH-01): only orders that
/// reduce the position its own fills hold in its contract, net of the
/// reducing orders it already has working. A strategy's exits run through
/// a gap the same way; an order that opens or adds to a position waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExitRoom {
    /// The side that reduces (`SELL` for a long, `BUY` for a short), if the
    /// run holds anything.
    side: Option<&'static str>,
    /// Units that side may still send.
    left: i64,
}

impl ExitRoom {
    /// From the run's own rows on one side, for one contract.
    pub fn of(
        rows: &[super::store::OrderRow],
        symbol: &str,
        exchange: &str,
        product: &str,
    ) -> Self {
        let same = |o: &super::store::OrderRow| {
            o.symbol == symbol && o.exchange == exchange && o.product == product
        };
        let mine: Vec<super::store::OrderRow> = rows.iter().filter(|o| same(o)).cloned().collect();
        let net = super::store::holdings(&mine)
            .iter()
            .map(|h| h.quantity)
            .sum::<i64>();
        let side = match net.signum() {
            1 => Some("SELL"),
            -1 => Some("BUY"),
            _ => None,
        };
        let working: i64 = mine
            .iter()
            .filter(|o| Some(o.action.as_str()) == side)
            .filter(|o| !super::store::TERMINAL.contains(&o.status.as_str()))
            .map(|o| (o.quantity - o.filled_quantity).max(0))
            .sum();
        Self {
            side,
            left: (net.abs() - working).max(0),
        }
    }

    /// Whether this order only reduces what is held; if so it is counted.
    pub fn take(&mut self, action: &str, quantity: i64) -> bool {
        if self.side != Some(action) || quantity <= 0 || quantity > self.left {
            return false;
        }
        self.left -= quantity;
        true
    }
}

/// What the platform says about an order now.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub status: &'static str,
    pub filled: i64,
    pub average_price: Option<f64>,
}

/// Read an order status row (sandbox or broker) into engine terms.
pub fn progress(row: &Value, ordered: i64) -> Option<Progress> {
    let word = row
        .get("order_status")
        .or_else(|| row.get("status"))
        .and_then(Value::as_str)?;
    let status = status_word(word)?;
    let int = |k: &str| {
        row.get(k).and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_f64().map(|f| f as i64))
                .or_else(|| {
                    v.as_str()
                        .and_then(|s| s.trim().parse::<f64>().ok())
                        .map(|f| f as i64)
                })
        })
    };
    let reported = int("filled_quantity").unwrap_or(0);
    let filled = if status == "filled" {
        if reported > 0 {
            reported
        } else {
            int("quantity").unwrap_or(ordered)
        }
    } else {
        reported.max(0)
    };
    let average_price = row
        .get("average_price")
        .and_then(|v| {
            v.as_f64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
        .filter(|p| p.is_finite() && *p > 0.0);
    Some(Progress {
        status,
        filled,
        average_price,
    })
}

/// The engine's order frame for one intent.
pub fn frame(
    intent_id: i64,
    status: &str,
    filled: i64,
    average_price: Option<f64>,
    orderid: Option<&str>,
    text: Option<&str>,
    time_ms: i64,
) -> Value {
    json!({
        "intentId": intent_id,
        "status": status,
        "filledQty": filled,
        "avgFillPrice": average_price,
        "orderRef": orderid,
        "text": text,
        "time": time_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(
        action: &str,
        quantity: i64,
        filled: i64,
        status: &str,
    ) -> super::super::store::OrderRow {
        super::super::store::OrderRow {
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            product: "MIS".into(),
            action: action.into(),
            quantity,
            filled_quantity: filled,
            average_price: Some(100.0),
            status: status.into(),
            ..Default::default()
        }
    }

    /// ARCH-01: while entries wait, only what reduces the run's own
    /// position goes, net of reducing orders already working.
    #[test]
    fn exit_room_lets_only_reducing_orders_through() {
        // Flat: everything is an entry.
        let mut room = ExitRoom::of(&[], "SBIN", "NSE", "MIS");
        assert!(!room.take("BUY", 1));
        assert!(!room.take("SELL", 1));
        // Long 5 with a working SELL 2: SELL 3 more at most, never BUY.
        let rows = vec![row("BUY", 5, 5, "filled"), row("SELL", 2, 0, "working")];
        let mut room = ExitRoom::of(&rows, "SBIN", "NSE", "MIS");
        assert!(!room.take("BUY", 1), "adds to the long");
        assert!(!room.take("SELL", 4), "would turn it short");
        assert!(room.take("SELL", 2));
        assert!(room.take("SELL", 1));
        assert!(!room.take("SELL", 1), "nothing left to reduce");
        // Short 3: BUY reduces. Another contract does not count.
        let mut other = row("BUY", 9, 9, "filled");
        other.symbol = "INFY".into();
        let rows = vec![row("SELL", 3, 3, "filled"), other];
        let mut room = ExitRoom::of(&rows, "SBIN", "NSE", "MIS");
        assert!(!room.take("SELL", 1));
        assert!(room.take("BUY", 3));
    }

    fn intent(kind: &str, ty: &str, qty: f64, qty_type: &str) -> Value {
        json!({
            "intentId": 4, "kind": kind, "side": "buy", "qty": qty, "qtyType": qty_type,
            "type": ty, "limit": 101.5, "trigger": 100.0, "tag": "long",
            "instrument": {"symbol": "SBIN", "exchange": "NSE"}, "product": "",
            "positionRef": 1, "bar": {"index": 3, "time": 0}
        })
    }

    #[test]
    fn intents_become_orders_in_whole_units() {
        match plan(&intent("place", "market", 2.0, "lots"), Some(75.0)) {
            Planned::Place(p) => {
                assert_eq!(p.quantity, 150);
                assert_eq!(p.pricetype, "MARKET");
                assert_eq!(p.action, "BUY");
                assert_eq!(p.tag, "long");
            }
            other => panic!("{:?}", other),
        }
        assert!(matches!(
            plan(&intent("place", "stopLimit", 1.0, "units"), None),
            Planned::Place(Placement {
                pricetype: "SL",
                price: Some(_),
                trigger_price: Some(_),
                ..
            })
        ));
        assert!(matches!(
            plan(&intent("place", "market", 1.5, "units"), None),
            Planned::Refuse { reason, .. } if reason.contains("whole number")
        ));
        assert!(matches!(
            plan(&intent("place", "market", 1.0, "cash"), None),
            Planned::Refuse { reason, .. } if reason.contains("counted in cash")
        ));
        assert!(matches!(
            plan(&intent("place", "market", 1.0, "lots"), None),
            Planned::Refuse { reason, .. } if reason.contains("lot size")
        ));
        // Two lots of 0.00001 BTC are never 2 BTC, nor 100,000 lots one.
        for lots in [2.0, 100_000.0] {
            assert!(matches!(
                plan(&intent("place", "market", lots, "lots"), Some(0.00001)),
                Planned::Refuse { reason, .. }
                    if reason.contains("one lot of this instrument is 0.00001")
                        && reason.contains("in units")
            ));
        }
        assert!(matches!(
            plan(&intent("cancel", "market", 1.0, "units"), None),
            Planned::Cancel { tag, .. } if tag == "long"
        ));
        assert!(matches!(
            plan(&intent("bracket", "market", 1.0, "units"), None),
            Planned::Unroutable { .. }
        ));
    }

    #[test]
    fn a_stop_never_closes_more_than_or_against_what_is_held() {
        assert_eq!(exit_cap(0, 5), ExitCap::Nothing);
        assert_eq!(exit_cap(3, 0), ExitCap::DestinationFlat);
        assert_eq!(exit_cap(3, -2), ExitCap::Opposite);
        assert_eq!(exit_cap(-3, 4), ExitCap::Opposite);
        assert_eq!(
            exit_cap(3, 10),
            ExitCap::Close {
                units: 3,
                capped: false
            }
        );
        assert_eq!(
            exit_cap(-10, -4),
            ExitCap::Close {
                units: 4,
                capped: true
            }
        );
        assert_eq!(
            exit_cap(i64::MIN, i64::MIN),
            ExitCap::Close {
                units: i64::MAX,
                capped: false
            }
        );
    }

    #[test]
    fn platform_words_become_engine_frames() {
        let p = progress(
            &json!({"order_status": "complete", "quantity": 10, "average_price": 101.25}),
            10,
        )
        .unwrap();
        assert_eq!(p.status, "filled");
        assert_eq!(p.filled, 10);
        assert_eq!(p.average_price, Some(101.25));
        let p = progress(&json!({"order_status": "open", "filled_quantity": 3}), 10).unwrap();
        assert_eq!((p.status, p.filled), ("working", 3));
        // In-between broker states are working, so a Stop waits on them.
        for word in ["validation pending", "Cancel Pending", "open pending"] {
            let p = progress(&json!({"order_status": word, "filled_quantity": 2}), 5).unwrap();
            assert_eq!((p.status, p.filled), ("working", 2), "{}", word);
        }
        assert!(progress(&json!({"order_status": "a word nobody uses"}), 1).is_none());
        let f = frame(4, "filled", 10, Some(1.0), Some("OID"), None, 5);
        assert_eq!(f["intentId"], 4);
        assert_eq!(f["filledQty"], 10);
        assert_eq!(product_for(""), "MIS");
        assert_eq!(product_for("cnc"), "CNC");
    }
}
