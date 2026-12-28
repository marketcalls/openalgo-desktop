//! CoinDCX order, trade and position books (web `api/order_api.py`, the
//! raw reads and the book functions).
//!
//! Futures books are signed `POST` list calls, paged 100 rows at a time
//! (at most 20 pages), that need a `side`, so both sides are read. Spot has
//! no call that lists every open order: `active_orders` needs a market, so
//! the markets looked at are those orders were sent to (`markets.rs`),
//! those whose coin has a locked balance (a resting sell locks the coin)
//! and those of today's fills. A read that fails is an error, never an
//! empty book.

use super::client::{failure, Effect, Reply};
use super::mapping::{self, to_number, Kind, RawPosition, Row, EXCHANGE, MARGIN_CURRENCY};
use super::ratelimit::Clock;
use super::CoinDcxBroker;
use crate::brokers::common::book_span::Span;
use crate::brokers::types::{AuthToken, ExactRow, Order, Position, Proof, Trade};
use crate::error::{AppError, Result};
use chrono::{TimeZone, Utc};
use reqwest::Method;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const FUTURES_ORDERS: &str = "/exchange/v1/derivatives/futures/orders";
const PAGE_SIZE: usize = 100;
const MAX_PAGES: usize = 20;
/// Order ids one `status_multiple` read takes (CoinDCX's documentation; the
/// web asks for 50).
const IDS_PER_READ: usize = 10;
pub const FUTURES_OPEN_STATUSES: &str = "open,partially_filled,untriggered";
const FUTURES_FINISHED_STATUSES: &str = "filled,partially_cancelled,cancelled,rejected";
const FUTURES_FILLED_STATUSES: &str = "filled,partially_filled,partially_cancelled";
/// Trades one `trade_history` read returns at most (web).
const SPOT_TRADES: usize = 500;
/// Cash legs, never reported as spot holdings.
const SPOT_CASH: [&str; 2] = ["INR", "USDT"];

/// When an order was placed, and when it last filled or ended.
fn times(o: &Value) -> [Option<i64>; 2] {
    ["created_at", "updated_at"].map(|k| mapping::epoch_ms(o.get(k)))
}

/// Whether the rows came newest first and reach back past `start_ms`: what
/// was not read is then older still.
fn reaches_past(rows: &[Value], start_ms: i64) -> bool {
    let created: Vec<i64> = rows
        .iter()
        .filter_map(|o| mapping::epoch_ms(o.get("created_at")))
        .collect();
    created.len() == rows.len()
        && created.windows(2).all(|w| w[0] >= w[1])
        && created.last().is_some_and(|at| *at < start_ms)
}

/// The day of `at_ms` in IST, `YYYY-MM-DD`.
fn ist_day(at_ms: i64) -> String {
    Utc.timestamp_millis_opt(at_ms)
        .single()
        .map(|t| {
            t.with_timezone(&crate::clock::ist_offset())
                .format("%Y-%m-%d")
                .to_string()
        })
        .unwrap_or_default()
}

fn futures_orders_body(statuses: &str, side: &str) -> Value {
    json!({
        "status": statuses,
        "side": side,
        "margin_currency_short_name": [MARGIN_CURRENCY],
    })
}

fn too_many_pages(path: &str) -> AppError {
    AppError::Broker(format!(
        "CoinDCX {} returned more than {} pages",
        path, MAX_PAGES
    ))
}

fn dicts(list: &[Value]) -> impl Iterator<Item = &Value> {
    list.iter().filter(|v| v.is_object())
}

/// A list answer, or the read's failure.
fn list_of(r: &Reply) -> Result<&Vec<Value>> {
    match r.list() {
        Some(l) if r.ok() => Ok(l),
        _ => Err(failure(r)),
    }
}

impl CoinDcxBroker {
    /// One signed read.
    pub(crate) async fn signed(
        &self,
        auth: &AuthToken,
        method: Method,
        path: &str,
        body: &Value,
        clock: Clock,
    ) -> Result<Reply> {
        let creds = super::auth::credentials(auth)?;
        self.rest()
            .private(creds, (method, path), body, clock, Effect::Read)
            .await
    }

    /// One signed call that may change an order, a position or a setting:
    /// repeated only after a plain HTTP 429 (`client`).
    pub(crate) async fn write(
        &self,
        auth: &AuthToken,
        path: &str,
        body: &Value,
        clock: Clock,
    ) -> Result<Reply> {
        let creds = super::auth::credentials(auth)?;
        self.rest()
            .private(creds, (Method::POST, path), body, clock, Effect::Write)
            .await
    }

    /// Every page of a futures list call (web `_paged`).
    pub(super) async fn paged(
        &self,
        auth: &AuthToken,
        path: &str,
        body: &Value,
    ) -> Result<Vec<Value>> {
        match self.pages(auth, path, body).await? {
            (rows, true) => Ok(rows),
            (_, false) => Err(too_many_pages(path)),
        }
    }

    /// The pages of a futures list call, and whether they are all of them.
    async fn pages(
        &self,
        auth: &AuthToken,
        path: &str,
        body: &Value,
    ) -> Result<(Vec<Value>, bool)> {
        let mut out = Vec::new();
        for page in 1..=MAX_PAGES {
            let mut payload = body.clone();
            payload["page"] = json!(page.to_string());
            payload["size"] = json!(PAGE_SIZE.to_string());
            let r = self
                .signed(auth, Method::POST, path, &payload, Clock::Private)
                .await?;
            let rows = list_of(&r)?;
            out.extend(dicts(rows).cloned());
            if rows.len() < PAGE_SIZE {
                return Ok((out, true));
            }
        }
        Ok((out, false))
    }

    /// Every working futures order, on both sides (CoinDCX requires
    /// `side`) and of any day.
    async fn open_futures_orders(&self, auth: &AuthToken) -> Result<Vec<Row>> {
        let mut out = Vec::new();
        for side in ["buy", "sell"] {
            let body = futures_orders_body(FUTURES_OPEN_STATUSES, side);
            let rows = self.paged(auth, FUTURES_ORDERS, &body).await?;
            out.extend(rows.into_iter().map(|v| Row::new(Kind::Futures, v)));
        }
        Ok(out)
    }

    /// Futures orders of these statuses placed, filled or ended in `span`.
    /// CoinDCX filters by status only, so the account's whole history is read,
    /// up to the page limit; past it, what was read still holds those of `span`
    /// when it came newest first.
    async fn futures_orders_of(
        &self,
        auth: &AuthToken,
        statuses: &str,
        span: Span,
    ) -> Result<Vec<Row>> {
        let now = self.rest().now_ms();
        let mut out = Vec::new();
        for side in ["buy", "sell"] {
            let body = futures_orders_body(statuses, side);
            let (rows, all) = self.pages(auth, FUTURES_ORDERS, &body).await?;
            if !all && !reaches_past(&rows, span.start_ms(now)) {
                return Err(too_many_pages(FUTURES_ORDERS));
            }
            out.extend(
                rows.into_iter()
                    .filter(|o| span.has(now, &times(o)))
                    .map(|v| Row::new(Kind::Futures, v)),
            );
        }
        Ok(out)
    }

    /// Ids of the open futures orders (cancel-all reads them first).
    pub(crate) async fn open_futures_order_ids(&self, auth: &AuthToken) -> Result<Vec<String>> {
        Ok(self
            .open_futures_orders(auth)
            .await?
            .iter()
            .map(|o| o.str("id"))
            .filter(|id| !id.is_empty())
            .collect())
    }

    pub(crate) async fn spot_balances(&self, auth: &AuthToken) -> Result<Vec<Value>> {
        let r = self
            .signed(
                auth,
                Method::POST,
                "/exchange/v1/users/balances",
                &json!({}),
                Clock::Private,
            )
            .await?;
        Ok(dicts(list_of(&r)?).cloned().collect())
    }

    async fn spot_trades(&self, auth: &AuthToken, span: Span) -> Result<Vec<Value>> {
        let body = json!({
            "limit": SPOT_TRADES,
            "sort": "asc",
            "from_timestamp": span.start_ms(self.rest().now_ms()),
        });
        let r = self
            .signed(
                auth,
                Method::POST,
                "/exchange/v1/orders/trade_history",
                &body,
                Clock::Private,
            )
            .await?;
        Ok(dicts(list_of(&r)?).cloned().collect())
    }

    /// Spot markets that may hold open orders (web `_spot_markets_to_check`).
    fn spot_markets_to_check(&self, balances: &[Value], trades: &[Value]) -> Vec<String> {
        let mut markets: BTreeSet<String> = self.order_markets.markets().into_iter().collect();
        let locked: BTreeSet<String> = balances
            .iter()
            .filter(|b| to_number(b.get("locked_balance")).unwrap_or(0.0) > 0.0)
            .map(|b| mapping::text(b.get("currency")).to_ascii_uppercase())
            .collect();
        if !locked.is_empty() {
            let snap = self.resolver().snapshot();
            markets.extend(
                snap.rows()
                    .iter()
                    .filter(|r| {
                        r.exchange == EXCHANGE
                            && r.instrument_type == "SPOT"
                            && locked.contains(&r.name)
                    })
                    .map(|r| r.brsymbol.clone()),
            );
        }
        markets.extend(
            trades
                .iter()
                .map(|t| mapping::text(t.get("symbol")))
                .filter(|s| !s.is_empty()),
        );
        markets.into_iter().collect()
    }

    /// Every open spot order this app can list, given the balances (a
    /// resting buy locks only INR or USDT, which names no market).
    pub(crate) async fn listed_spot_orders(
        &self,
        auth: &AuthToken,
        balances: &[Value],
    ) -> Result<Vec<Row>> {
        let trades = self.spot_trades(auth, Span::Today).await?;
        let markets = self.spot_markets_to_check(balances, &trades);
        Ok(self.spot_open_orders(auth, &markets).await?.rows)
    }

    async fn spot_open_orders(&self, auth: &AuthToken, markets: &[String]) -> Result<Proof<Row>> {
        let mut out = Vec::new();
        let mut whole = true;
        let looked_at = self.rest().now_ms();
        let mut nothing_open = Vec::new();
        for market in markets {
            let r = self
                .signed(
                    auth,
                    Method::POST,
                    "/exchange/v1/orders/active_orders",
                    &json!({"market": market}),
                    Clock::ActiveOrders,
                )
                .await?;
            let orders = match r.object() {
                Some(o) if r.ok() => o.get("orders").and_then(Value::as_array).cloned(),
                _ => return Err(failure(&r)),
            };
            // An answer without the list says nothing about the market.
            whole &= orders.is_some();
            if orders.as_ref().is_some_and(Vec::is_empty) {
                nothing_open.push(market.clone());
            }
            out.extend(
                orders
                    .unwrap_or_default()
                    .into_iter()
                    .filter(Value::is_object)
                    .map(|v| Row::new(Kind::Spot, v)),
            );
        }
        self.order_markets
            .nothing_open(nothing_open, looked_at)
            .await;
        Ok(Proof::read(out, whole, &[EXCHANGE]))
    }

    async fn spot_orders_by_ids(&self, auth: &AuthToken, ids: &[i64]) -> Result<Proof<Row>> {
        let mut out = Vec::new();
        let mut whole = true;
        for chunk in ids.chunks(IDS_PER_READ) {
            let r = self
                .signed(
                    auth,
                    Method::POST,
                    "/exchange/v1/orders/status_multiple",
                    &json!({"ids": chunk}),
                    Clock::Private,
                )
                .await?;
            if !r.ok() {
                return Err(failure(&r));
            }
            let rows = match r.data.as_ref() {
                Some(Value::Object(o)) => o.get("orders").and_then(Value::as_array).cloned(),
                Some(Value::Array(a)) => Some(a.clone()),
                _ => None,
            };
            whole &= rows.is_some();
            out.extend(
                rows.unwrap_or_default()
                    .into_iter()
                    .filter(Value::is_object)
                    .map(|v| Row::new(Kind::Spot, v)),
            );
        }
        Ok(Proof::read(out, whole, &[EXCHANGE]))
    }

    /// Every working order, whatever day it was placed, plus the orders
    /// that were placed, filled or ended in `span` (web `get_order_book`:
    /// today).
    ///
    /// The web keeps the futures orders placed today only, so a stop or a
    /// limit still working at CoinDCX leaves its book at midnight.
    ///
    /// It is not whole when an answer came without its list of spot orders, or
    /// when there may be more trades, and with them orders, than one read shows.
    pub(crate) async fn order_book(
        &self,
        auth: &AuthToken,
        span: Span,
    ) -> Result<Proof<ExactRow<Order>>> {
        // Open first: an order that fills between the two reads is in the
        // second, and its later row is the one kept.
        let open = self.open_futures_orders(auth).await?;
        let mut rows = self
            .futures_orders_of(auth, FUTURES_FINISHED_STATUSES, span)
            .await?;
        let ended: BTreeSet<String> = rows.iter().map(|o| o.str("id")).collect();
        rows.extend(open.into_iter().filter(|o| !ended.contains(&o.str("id"))));
        let balances = self.spot_balances(auth).await?;
        let trades = self.spot_trades(auth, span).await?;
        let markets = self.spot_markets_to_check(&balances, &trades);
        let spot = self.spot_open_orders(auth, &markets).await?;
        let mut whole = spot.unread.is_empty() && trades.len() < SPOT_TRADES;
        let seen: BTreeSet<String> = spot.rows.iter().map(|o| o.str("id")).collect();
        let traded: BTreeSet<i64> = trades
            .iter()
            .map(|t| mapping::text(t.get("order_id")))
            .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
            .filter(|id| !seen.contains(id))
            .filter_map(|id| id.parse().ok())
            .collect();
        rows.extend(spot.rows);
        if !traded.is_empty() {
            let ids: Vec<i64> = traded.into_iter().collect();
            let done = self.spot_orders_by_ids(auth, &ids).await?;
            whole &= done.unread.is_empty();
            rows.extend(done.rows);
        }
        let symbols = self.resolver();
        let rows = rows.iter().map(|o| mapping::map_order(o, symbols));
        Ok(Proof::read(rows.collect(), whole, &[EXCHANGE]))
    }

    /// The fills of `span` (web `get_trade_book`: today's): futures trades per
    /// traded pair, which are asked for by day, then the spot trade history,
    /// which may have more than one read shows.
    pub(crate) async fn trade_book(
        &self,
        auth: &AuthToken,
        span: Span,
    ) -> Result<Proof<ExactRow<Trade>>> {
        let now = self.rest().now_ms();
        let pairs: BTreeSet<String> = self
            .futures_orders_of(auth, FUTURES_FILLED_STATUSES, span)
            .await?
            .iter()
            .map(|o| o.str("pair"))
            .filter(|p| !p.is_empty())
            .collect();
        let mut rows = Vec::new();
        for pair in pairs {
            let body = json!({
                "pair": pair,
                "from_date": ist_day(span.start_ms(now)),
                "to_date": ist_day(now),
                "margin_currency_short_name": [MARGIN_CURRENCY],
            });
            let fills = self
                .paged(auth, "/exchange/v1/derivatives/futures/trades", &body)
                .await?;
            rows.extend(fills.into_iter().map(|v| Row::new(Kind::Futures, v)));
        }
        let spot = self.spot_trades(auth, span).await?;
        let whole = spot.len() < SPOT_TRADES;
        rows.extend(spot.into_iter().map(|v| Row::new(Kind::Spot, v)));
        let symbols = self.resolver();
        let rows = rows.iter().map(|t| mapping::map_trade(t, symbols));
        Ok(Proof::read(rows.collect(), whole, &[EXCHANGE]))
    }

    pub(crate) async fn futures_positions(&self, auth: &AuthToken) -> Result<Vec<Value>> {
        self.paged(
            auth,
            "/exchange/v1/derivatives/futures/positions",
            &json!({"margin_currency_short_name": [MARGIN_CURRENCY]}),
        )
        .await
    }

    /// The OpenAlgo spot market that carries a coin's balance: the INR
    /// market first, then USDT (web `_spot_market_for_coin`).
    fn spot_market_for_coin(&self, coin: &str) -> Option<String> {
        ["INR", "USDT"].iter().find_map(|q| {
            self.resolver()
                .by_symbol(EXCHANGE, &format!("{}{}", coin, q))
                .filter(|r| r.instrument_type == "SPOT")
                .map(|r| r.brsymbol)
        })
    }

    /// Open futures positions plus spot holdings read from balances (web
    /// `get_positions`). Either half failing fails the read: never a flat
    /// book.
    pub(crate) async fn raw_positions(&self, auth: &AuthToken) -> Result<Vec<RawPosition>> {
        let mut out: Vec<RawPosition> = self
            .futures_positions(auth)
            .await?
            .iter()
            .filter(|p| RawPosition::futures_shown(p))
            .map(RawPosition::futures)
            .collect();
        for b in self.spot_balances(auth).await? {
            let coin = mapping::text(b.get("currency")).to_ascii_uppercase();
            if coin.is_empty() || SPOT_CASH.contains(&coin.as_str()) {
                continue;
            }
            let total = mapping::to_decimal(b.get("balance")).unwrap_or_default()
                + mapping::to_decimal(b.get("locked_balance")).unwrap_or_default();
            if total <= rust_decimal::Decimal::ZERO {
                continue;
            }
            let Some(market) = self.spot_market_for_coin(&coin) else {
                continue;
            };
            out.push(RawPosition {
                kind: Kind::Spot,
                name: market,
                id: String::new(),
                size: total.normalize(),
                avg_price: None,
                ltp: None,
            });
        }
        Ok(out)
    }

    /// Set each position's last price from the live snapshots (web
    /// `attach_prices`). A price that cannot be read, or not in time while
    /// CoinDCX limits its price host, leaves it unset: the position still
    /// shows, without a last price.
    pub(crate) async fn attach_prices(&self, positions: &mut [RawPosition]) {
        let need = |k: Kind| positions.iter().any(|p| p.kind == k);
        let (futures, spot) = (need(Kind::Futures), need(Kind::Spot));
        let snaps = async {
            let f = if futures {
                Some(self.market.snapshot(super::data::Product::Futures).await?)
            } else {
                None
            };
            let s = if spot {
                Some(self.market.snapshot(super::data::Product::Spot).await?)
            } else {
                None
            };
            Ok::<_, AppError>((f, s))
        };
        let (f, s) = match snaps.await {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("CoinDCX last prices unavailable: {}", e.code());
                return;
            }
        };
        for p in positions.iter_mut() {
            p.ltp = match p.kind {
                Kind::Spot => s
                    .as_ref()
                    .and_then(|m| m.get(&p.name))
                    .and_then(|r| to_number(r.get("last_price"))),
                Kind::Futures => f
                    .as_ref()
                    .and_then(|m| m.get(&p.name))
                    .and_then(|r| to_number(r.get("ls"))),
            };
        }
    }

    pub(crate) async fn positions(&self, auth: &AuthToken) -> Result<Vec<ExactRow<Position>>> {
        let mut raw = self.raw_positions(auth).await?;
        self.attach_prices(&mut raw).await;
        let symbols = self.resolver();
        Ok(raw
            .iter()
            .map(|p| mapping::map_position(p, symbols))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_is_named_in_ist() {
        // 04:00 UTC is 09:30 IST; the day began at 18:30 UTC on the 17th.
        let at = |day, hour, minute| {
            let utc = Utc.with_ymd_and_hms(2026, 12, day, hour, minute, 0);
            ist_day(utc.unwrap().timestamp_millis())
        };
        assert_eq!(at(18, 4, 0), "2026-12-18");
        assert_eq!(at(17, 18, 30), "2026-12-18");
        assert_eq!(at(17, 18, 29), "2026-12-17");
    }

    /// Past the page limit the rows read still hold today's only when they
    /// came newest first and reach back to an earlier day.
    #[test]
    fn a_long_history_must_reach_back_past_today() {
        let at = |created: &[i64]| -> Vec<Value> {
            created.iter().map(|c| json!({"created_at": c})).collect()
        };
        assert!(reaches_past(&at(&[30, 20, 9]), 10));
        assert!(!reaches_past(&at(&[30, 20, 10]), 10));
        assert!(!reaches_past(&at(&[9, 20, 30]), 10));
        assert!(!reaches_past(&[json!({"created_at": 9}), json!({})], 10));
        assert!(!reaches_past(&[], 10));
    }
}
