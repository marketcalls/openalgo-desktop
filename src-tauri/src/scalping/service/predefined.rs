//! The predefined stop-loss and target an order of the page carries, as the
//! trader entered them: `{"sl": {"value", "unit"}, "target": {..}, "price"}`,
//! with `PTS` or `PCT` as the unit and the price the page measures them from,
//! when it has a fresh one.

use super::{err, py_float, text};
use crate::scalping::monitor::{Distance, Levels};
use crate::services::core::Reply;
use serde_json::{Map, Value};

const UNREADABLE: &str =
    "The predefined stop-loss and target could not be read, so nothing was sent. Reload the page and enter them again.";

/// One of the two; `Err` when it is not a distance above zero.
fn distance(v: Option<&Value>, invalid: &str) -> Result<Option<Distance>, Reply> {
    let Some(v) = v.filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let fields = v.as_object().ok_or_else(|| err(400, UNREADABLE))?;
    let value = fields.get("value").and_then(|v| py_float(v).ok());
    let value = value.filter(|v| v.is_finite() && *v > 0.0);
    let percent = match text(fields, "unit").as_str() {
        "PTS" => false,
        "PCT" => true,
        _ => return Err(err(400, UNREADABLE)),
    };
    let value = value.ok_or_else(|| err(400, invalid))?;
    Ok(Some(Distance { value, percent }))
}

/// The levels in an order's request, none when it brings none. An order whose
/// levels cannot be used is not sent: the trader counts on them.
pub(super) fn levels(body: &Map<String, Value>) -> Result<Option<Levels>, Reply> {
    let Some(sent) = body.get("predefined").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let sent = sent.as_object().ok_or_else(|| err(400, UNREADABLE))?;
    let sl = distance(
        sent.get("sl"),
        "Enter a stop-loss above 0, or untick SL. Nothing was sent.",
    )?;
    if sl.is_some_and(|d| d.percent && d.value >= 100.0) {
        return Err(err(
            400,
            "Enter a stop-loss below 100%, or untick SL. Nothing was sent.",
        ));
    }
    let target = distance(
        sent.get("target"),
        "Enter a target above 0, or untick Target. Nothing was sent.",
    )?;
    if sl.is_none() && target.is_none() {
        return Ok(None);
    }
    let price = sent.get("price").and_then(|p| py_float(p).ok());
    let price = price.filter(|p| p.is_finite() && *p > 0.0);
    Ok(Some(Levels::new(sl, target, price)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(predefined: Value) -> Result<Option<Levels>, String> {
        let body = json!({ "predefined": predefined });
        levels(body.as_object().unwrap()).map_err(|r| r.message().to_string())
    }

    #[test]
    fn levels_are_read_or_the_order_is_not_sent() {
        assert_eq!(read(Value::Null), Ok(None));
        assert_eq!(read(json!({"sl": null, "price": 100})), Ok(None));
        let sl = Distance {
            value: 5.0,
            percent: false,
        };
        let target = Distance {
            value: 10.0,
            percent: true,
        };
        assert_eq!(
            read(json!({"sl": {"value": 5, "unit": "PTS"},
                "target": {"value": "10", "unit": "PCT"}, "price": 0})),
            Ok(Some(Levels::new(Some(sl), Some(target), None)))
        );
        for (bad, says) in [
            (json!({"sl": {"value": 0, "unit": "PTS"}}), "above 0"),
            (json!({"sl": {"value": "x", "unit": "PTS"}}), "above 0"),
            (json!({"sl": {"value": 100, "unit": "PCT"}}), "below 100%"),
            (
                json!({"target": {"value": -1, "unit": "PTS"}}),
                "target above 0",
            ),
            (json!({"sl": {"value": 5}}), "could not be read"),
            (json!({"sl": 5}), "could not be read"),
            (json!("5"), "could not be read"),
        ] {
            let why = read(bad.clone()).unwrap_err();
            assert!(why.contains(says), "{bad}: {why}");
        }
    }
}
