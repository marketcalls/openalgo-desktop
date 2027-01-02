//! How a tool's answer becomes the figures of a view, where it is not the
//! tool's own JSON (the web's `services/agent/view_shapes.py`).

use crate::agent::contract::frames::Frame;
use serde_json::{json, Map, Value};

/// An option chain as call and put open interest by strike. A leg the broker
/// sent no open interest for has null, and the chain's own notices say so.
pub fn open_interest(chain: &Map<String, Value>) -> Value {
    let figure = |of: Option<&Value>, key: &str| of.and_then(|v| v.get(key)).cloned();
    let strikes = chain.get("chain").and_then(Value::as_array);
    let rows: Vec<Value> = strikes
        .into_iter()
        .flatten()
        .filter(|row| row.is_object())
        .map(|row| {
            json!({
                "strike": row.get("strike"),
                "call_oi": figure(row.get("ce"), "oi"),
                "put_oi": figure(row.get("pe"), "oi"),
            })
        })
        .collect();
    let mut out = Map::new();
    out.insert("underlying".into(), json!(chain.get("underlying")));
    out.insert("expiry_date".into(), json!(chain.get("expiry_date")));
    out.insert("atm_strike".into(), json!(chain.get("atm_strike")));
    out.insert("spot".into(), json!(chain.get("underlying_ltp")));
    out.insert("rows".into(), Value::Array(rows));
    if let Some(said) = chain.get("notices") {
        out.insert("notices".into(), said.clone());
    }
    Value::Object(out)
}

/// The premium chart a tool drew, as rows of `{time, value}`; None when it
/// drew nothing.
pub fn premium(drawn: &[Frame]) -> Option<Value> {
    let spec = drawn.iter().find_map(|frame| match frame {
        Frame::Viz { kind, spec, .. } if kind == "candles" => Some(spec),
        _ => None,
    })?;
    let bars = spec.get("bars").and_then(Value::as_array)?;
    let rows: Vec<Value> = bars
        .iter()
        .map(|bar| json!({"time": bar.get("time"), "value": bar.get("close")}))
        .collect();
    let last = rows.last().map(|row| row["value"].clone());
    Some(json!({
        "title": spec.get("symbol"),
        "subtitle": spec.get("subtitle"),
        "interval": spec.get("interval"),
        "value_label": spec.get("value_label"),
        "rows": rows,
        "last": last,
        "notices": spec.get("notices").cloned().unwrap_or(json!([])),
    }))
}

/// The first card of `kind` a tool drew, as the page draws it; None when it
/// drew none.
pub fn card(drawn: Vec<Frame>, kind: &str) -> Option<Value> {
    drawn.into_iter().find_map(|frame| match frame {
        Frame::Viz {
            kind: drawn,
            spec,
            title,
            source,
        } if drawn == kind => {
            Some(json!({"kind": drawn, "spec": spec, "title": title, "source": source}))
        }
        _ => None,
    })
}
