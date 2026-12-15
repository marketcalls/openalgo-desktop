//! The volatility surface (web `vol_surface_service.py`): implied
//! volatility of the OTM leg at each strike of a common grid, for each
//! asked expiry, from one batched quote per expiry.

use super::core::{broker_handle, float, num, Reply};
use super::history_tools_service::{data, option_symbol, strikes_for};
use super::market_data_service;
use super::options_service::{expiry_datetime, parse_option_symbol, GreeksInput};
use super::tools_service::{quote, resolve_reference, Reference};
use crate::analytics::{py_round, surface};
use crate::state::AppState;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use std::collections::HashMap;

/// The LTP of each symbol in a multiquotes answer (0 when it has none).
fn result_ltps(body: &Value) -> HashMap<String, f64> {
    body.get("results")
        .and_then(Value::as_array)
        .map(|rs| {
            rs.iter()
                .filter_map(|x| {
                    let s = x.get("symbol")?.as_str()?.to_string();
                    let d = x.get("data").unwrap_or(x);
                    Some((s, d.get("ltp").and_then(Value::as_f64).unwrap_or(0.0)))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// One cell of the surface: the option's implied volatility, or null when
/// it has no price or no positive IV.
fn iv_cell(sym: &str, exchange: &str, spot: f64, px: f64, now: DateTime<Utc>) -> Value {
    if px <= 0.0 {
        return Value::Null;
    }
    let Ok(c) = parse_option_symbol(sym) else {
        return Value::Null;
    };
    let g = GreeksInput::new(sym, exchange, &c, spot, px).calculate(now);
    g.body
        .get("implied_volatility")
        .and_then(Value::as_f64)
        .filter(|v| g.is_success() && *v > 0.0)
        .map(|v| float(py_round(v, 2)))
        .unwrap_or(Value::Null)
}

/// Days to an expiry, to one decimal (0 when it cannot be worked out).
fn expiry_dte(r: &Reference, e: &str, grid: &[f64], now: DateTime<Utc>) -> Value {
    grid.first()
        .and_then(|k| parse_option_symbol(&option_symbol(&r.base, e, *k, "CE")).ok())
        .and_then(|c| expiry_datetime(&c.expiry, &r.options_exchange, None))
        .map(|x| {
            let d = ((x - now).num_milliseconds() as f64 / 86_400_000.0).max(0.0);
            float(py_round(d, 1))
        })
        .unwrap_or(json!(0))
}

/// `POST /volsurface/api/surface-data`.
pub async fn vol_surface(
    ctx: &AppState,
    underlying: &str,
    exchange: &str,
    expiries: &[String],
    strike_count: usize,
) -> Reply {
    if expiries.is_empty() {
        return Reply::error(400, "At least one expiry is required");
    }
    let h = match broker_handle(ctx) {
        Ok(h) => h,
        Err(r) => return r,
    };
    let r = match resolve_reference(ctx, underlying, exchange) {
        Ok(r) => r,
        Err(e) => return e,
    };
    let q = match quote(ctx, &h, &r.quote_symbol, &r.quote_exchange).await {
        Ok(q) => q,
        Err(e) => {
            return Reply::error(
                e.status,
                format!("Failed to fetch LTP for {}: {}", r.base, e.message()),
            )
        }
    };
    if q.ltp == 0.0 || !q.ltp.is_finite() {
        return Reply::error(500, format!("No LTP for {}", r.base));
    }
    let mut per_expiry: Vec<(String, f64, Vec<f64>)> = Vec::new();
    for e in expiries {
        let strikes = strikes_for(ctx, &r, e);
        if strikes.is_empty() {
            tracing::warn!("No strikes found for {} expiry {}, skipping", r.base, e);
            continue;
        }
        if let Some((atm, w)) = surface::strike_window(&strikes, q.ltp, strike_count) {
            per_expiry.push((e.clone(), atm, w));
        }
    }
    if per_expiry.is_empty() {
        return Reply::error(404, "No valid expiry data found");
    }
    let windows: Vec<Vec<f64>> = per_expiry.iter().map(|(_, _, w)| w.clone()).collect();
    let grid = surface::common_grid(&windows);
    let atm = per_expiry[0].1;
    let now = ctx.now();
    let mut grid_rows = Vec::new();
    let mut info = Vec::new();
    for (e, _, _) in &per_expiry {
        let syms: Vec<(String, String)> = grid
            .iter()
            .map(|k| {
                (
                    option_symbol(&r.base, e, *k, surface::otm_side(*k, atm)),
                    r.options_exchange.clone(),
                )
            })
            .collect();
        // One batched quote call per expiry.
        let mq = market_data_service::multiquotes(ctx, &syms).await;
        let ltps = result_ltps(&mq.body);
        let row: Vec<Value> = syms
            .iter()
            .map(|(sym, _)| {
                let px = ltps.get(sym).copied().unwrap_or(0.0);
                iv_cell(sym, &r.options_exchange, q.ltp, px, now)
            })
            .collect();
        grid_rows.push(row);
        let dte = expiry_dte(&r, e, &grid, now);
        info.push(json!({"date": e, "dte": dte}));
    }
    data(json!({
        "underlying": r.base,
        "underlying_ltp": num(q.ltp),
        "atm_strike": float(atm),
        "strikes": grid,
        "expiries": info,
        "surface": grid_rows,
    }))
}
