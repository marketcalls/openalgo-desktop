//! What starts an automation besides a time: something that happens to an
//! order or a position of the trader's, or a call to its address
//! ([`super::webhooks`]; the web's `routine_triggers.py`).

use super::schedule::Said;
use super::store::{Fields, Routine, Trigger};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const SYMBOL_CHARS: usize = 40;

/// One thing in OpenAlgo an automation can wait for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum On {
    OrderPlaced,
    OrderFilled,
    OrderRejected,
    OrderCancelled,
    PositionClosed,
}

impl On {
    const ALL: [On; 5] = [
        On::OrderPlaced,
        On::OrderFilled,
        On::OrderRejected,
        On::OrderCancelled,
        On::PositionClosed,
    ];

    /// Its stable name, kept with the automation.
    pub fn as_str(self) -> &'static str {
        match self {
            On::OrderPlaced => "order_placed",
            On::OrderFilled => "order_filled",
            On::OrderRejected => "order_rejected",
            On::OrderCancelled => "order_cancelled",
            On::PositionClosed => "position_closed",
        }
    }

    /// What the trader reads, as the end of "When ...".
    fn label(self) -> &'static str {
        match self {
            On::OrderPlaced => "an order of yours is placed",
            On::OrderFilled => "an order of yours fills",
            On::OrderRejected => "an order of yours is rejected",
            On::OrderCancelled => "an order of yours is cancelled",
            On::PositionClosed => "an order to close a position of yours is placed (filled or not)",
        }
    }
}

/// What an automation waits for: of one symbol, or of any for an empty one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitsFor {
    pub on: On,
    #[serde(default)]
    pub symbol: String,
}

/// Whether `text` can be an OpenAlgo symbol, or an exchange.
pub fn is_symbol(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || "&_.:-".contains(c))
        && text.len() <= SYMBOL_CHARS
}

impl WaitsFor {
    /// From what a request sent.
    pub fn checked(raw: Option<&Value>) -> Said<WaitsFor> {
        let raw = raw.and_then(Value::as_object);
        let raw = raw.ok_or("An automation started by an event needs the event it waits for.")?;
        let text = |field: &str| raw.get(field).and_then(Value::as_str).unwrap_or("").trim();
        let (on, symbol) = (text("on").to_lowercase(), text("symbol").to_uppercase());
        let Some(on) = On::ALL.into_iter().find(|event| event.as_str() == on) else {
            let names = On::ALL.map(On::as_str).join(", ");
            return Err(format!("The event is one of {}.", names));
        };
        if !symbol.is_empty() && !is_symbol(&symbol) {
            return Err("The symbol is an OpenAlgo symbol such as SBIN or NIFTY24DECFUT.".into());
        }
        Ok(WaitsFor { on, symbol })
    }

    fn describe(&self) -> String {
        match self.symbol.as_str() {
            "" => format!("When {}", self.on.label()),
            symbol => format!("When {}, {} only", self.on.label(), symbol),
        }
    }
}

/// When an automation runs, in words.
pub fn described(routine: &Routine) -> String {
    when(routine.trigger, &routine.fields)
}

/// [`described`] for one that is not stored yet.
pub fn when(trigger: Trigger, fields: &Fields) -> String {
    let said = match trigger {
        Trigger::Schedule => fields.schedule.as_ref().map(|s| s.describe()),
        Trigger::Event => fields.event.as_ref().map(WaitsFor::describe),
        Trigger::Webhook => Some("When its webhook is called".into()),
    };
    said.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_event_is_one_automations_know_and_its_symbol_an_openalgo_one() {
        let event = json!({"on": "Order_Rejected", "symbol": " sbin "});
        let event = WaitsFor::checked(Some(&event)).unwrap();
        assert_eq!(
            json!(event),
            json!({"on": "order_rejected", "symbol": "SBIN"})
        );
        for (raw, says) in [
            (json!({"on": "price_moved"}), "order_placed"),
            (
                json!({"on": "order_filled", "symbol": "SBIN; rm"}),
                "OpenAlgo symbol",
            ),
            (
                json!({"on": "order_filled", "symbol": "S".repeat(41)}),
                "OpenAlgo symbol",
            ),
            (json!(null), "needs the event"),
        ] {
            let why = WaitsFor::checked(Some(&raw)).unwrap_err();
            assert!(why.contains(says), "{}: {}", raw, why);
        }
        for symbol in ["NIFTY24DECFUT", "M&M", "NSE:SBIN-EQ", "BAJAJ-AUTO"] {
            let raw = json!({"on": "order_filled", "symbol": symbol});
            assert_eq!(WaitsFor::checked(Some(&raw)).unwrap().symbol, symbol);
        }
    }

    #[test]
    fn it_is_said_in_words() {
        let of = |on, symbol: &str| WaitsFor {
            on,
            symbol: symbol.into(),
        };
        assert_eq!(
            of(On::OrderRejected, "SBIN").describe(),
            "When an order of yours is rejected, SBIN only"
        );
        assert_eq!(
            of(On::OrderFilled, "").describe(),
            "When an order of yours fills"
        );
    }
}
