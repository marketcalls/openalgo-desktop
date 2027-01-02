//! The bars of a script job: Historify first, then the broker, as they are.
//!
//! Both are read through the app's own history path, which checks the
//! instrument and the interval. A day with no bars stays a day with no bars:
//! nothing is filled in, and the script's kind says what is missing.

use super::kind::{Series, Span};
use crate::services::core::Reply;
use crate::services::market_data_service::history;
use crate::state::AppState;
use serde_json::Value;

/// Where bars were read from, in the words the trader knows.
pub const HISTORIFY: &str = "Historify";
pub const BROKER: &str = "the broker";

/// The bars read, oldest first, each as `/api/v1/history` answers it, and where
/// they came from.
#[derive(Debug, Clone, PartialEq)]
pub struct Bars {
    pub rows: Vec<Value>,
    pub source: &'static str,
}

fn rows_of(reply: Reply) -> Result<Vec<Value>, String> {
    if reply.status != 200 {
        return Err(reply.message());
    }
    match reply.body {
        Value::Object(mut body) => match body.remove("data") {
            Some(Value::Array(rows)) => Ok(rows),
            _ => Ok(Vec::new()),
        },
        _ => Ok(Vec::new()),
    }
}

/// The bars of `series` over `span`. An error is the broker's own sentence, or
/// the app's: with none stored there is nobody else to ask.
pub(super) async fn read(ctx: &AppState, series: &Series, span: Span) -> Result<Bars, String> {
    let ask = |source: &'static str| {
        history(
            ctx,
            &series.symbol,
            &series.exchange,
            &series.interval,
            span.from,
            span.to,
            source,
        )
    };
    if let Ok(stored) = rows_of(ask("db").await) {
        if !stored.is_empty() {
            return Ok(Bars {
                rows: stored,
                source: HISTORIFY,
            });
        }
    }
    Ok(Bars {
        rows: rows_of(ask("api").await)?,
        source: BROKER,
    })
}
