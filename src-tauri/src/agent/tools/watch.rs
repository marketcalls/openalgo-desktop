//! `watch_price` and `watch_order`: the bot comes back to its chat when a
//! price is met or an order ends (the web's `services/agent/tools/watch.py`).
//! What they set, and why they may not, is [`crate::agent::watches`]'s.

use super::account::STRATEGY_LABEL;
use super::check_back::{answer, row_in, send_to, text, NO_CHAT};
use super::market::{data_of, master, normalise::normalise_pair};
use super::numbers::as_number;
use super::service::{ServiceReply, ACCOUNT_OFF, SERVICE_TIMEOUT};
use super::specs;
use crate::agent::chat::build::whole_number;
use crate::agent::check_backs::{Setter, Told};
use crate::agent::contract::tool::{
    AgentTool, Surfaces, ToolCtx, ToolGroup, ToolOutcome, ToolSpec,
};
use crate::agent::unattended::TurnOrigin;
use crate::agent::watches::order_state::OrderState;
use crate::agent::watches::{self, Found, Wanted, TOOLKIT};
use async_trait::async_trait;
use serde_json::{json, Map, Value};
use std::sync::Arc;

const PRICE: &str = "watch_price";
const ORDER: &str = "watch_order";
const ID_CHARS: usize = 60;

const A_ROUTINE: &str = "A routine's run sets no watches: the routine runs again on its schedule.";

/// The toolkit: the typed chats, which a later answer can be read in.
pub const GROUP: ToolGroup = ToolGroup {
    key: TOOLKIT,
    surfaces: Surfaces::CHAT_AND_CHART,
    requires: &[],
    order: 78,
    description: "Watch a price and come back to a chat when it gets there.",
    build,
};

fn build(_ctx: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    [PRICE, ORDER]
        .into_iter()
        .filter_map(|name| specs::web_or_log(GROUP.key, name))
        .map(|spec| Arc::new(WatchTool(spec)) as Arc<dyn AgentTool>)
        .collect()
}

struct WatchTool(ToolSpec);

#[async_trait]
impl AgentTool for WatchTool {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }

    async fn call(&self, ctx: &ToolCtx, args: Map<String, Value>) -> ToolOutcome {
        let tool = self.0.name;
        let Some(by) = Setter::of(ctx) else {
            return answer(tool, "", Err(NO_CHAT.into()));
        };
        if ctx
            .unattended
            .is_some_and(|started| started.origin == TurnOrigin::Routine)
        {
            return answer(tool, "", Err(A_ROUTINE.into()));
        }
        if tool == ORDER {
            return answer(tool, "Not set.", watch_order(ctx, by, &args).await);
        }
        let app = &ctx.app;
        if let Some(row) = row_in(&args, "cancel") {
            let told = watches::cancel(app, &by.user, by.chat, row).await;
            return answer(tool, "", told);
        }
        if let Some(row) = row_in(&args, "change") {
            let told = watches::change_send_to(app, by, row, send_to(&args)).await;
            return answer(tool, "Not changed.", told);
        }
        match watch_price(ctx, by, &args).await {
            Ok(told) => answer(tool, "Not set.", told),
            Err(refused) => refused,
        }
    }
}

fn wanted(args: &Map<String, Value>) -> Wanted {
    Wanted {
        note: text(args, "note"),
        days: whole_number(args.get("days")).unwrap_or(0),
        send_to: send_to(args),
    }
}

async fn watch_price(
    ctx: &ToolCtx,
    by: Setter,
    args: &Map<String, Value>,
) -> Result<Told, ToolOutcome> {
    let listed = master(&ctx.app);
    let (symbol, exchange, _) = normalise_pair(&listed, args.get("symbol"), args.get("exchange"))?;
    if !listed(&symbol, &exchange) {
        return Ok(Err(format!("{} is not listed on {}.", symbol, exchange)));
    }
    let pair = json!({"symbol": symbol, "exchange": exchange});
    let now = price_now(ctx, pair.as_object().cloned().unwrap_or_default());
    let when = text(args, "when");
    let told = watches::set_price(&ctx.app, by, (symbol, exchange), &when, wanted(args), now);
    Ok(told.await)
}

/// What the instrument trades at; none when the broker does not say. A watch
/// needs no price to be set.
async fn price_now(ctx: &ToolCtx, pair: Map<String, Value>) -> Option<f64> {
    let label = "quotes_service.get_quotes";
    let quote = ctx.service_read(label, "quotes", pair).await.ok()?;
    as_number(&data_of(quote)["ltp"]).filter(|price| *price > 0.0)
}

/// An order id as the broker gave it: text, or the number some models make
/// of it.
fn order_id(value: Option<&Value>) -> Option<String> {
    let id = match value? {
        Value::String(text) => text.trim().to_string(),
        Value::Number(number) if number.is_i64() || number.is_u64() => number.to_string(),
        _ => return None,
    };
    let plain = !id.is_empty() && id.chars().count() <= ID_CHARS;
    (plain && !id.chars().any(char::is_whitespace)).then_some(id)
}

async fn watch_order(ctx: &ToolCtx, by: Setter, args: &Map<String, Value>) -> Told {
    let Some(id) = order_id(args.get("order_id")) else {
        return Err("Give the order id as the broker gave it.".into());
    };
    let read = read_order(ctx, id.clone());
    watches::set_order(&ctx.app, by, id, wanted(args), read).await
}

async fn read_order(ctx: &ToolCtx, id: String) -> Result<Found, String> {
    let asked = json!({"orderid": id, "strategy": STRATEGY_LABEL});
    let asked = asked.as_object().cloned().unwrap_or_default();
    let unread = || format!("Could not read order {} now: try again in a moment.", id);
    let body = match ctx.api_post("orderstatus", asked, SERVICE_TIMEOUT).await {
        ServiceReply::Answered {
            status: 200, body, ..
        } => body,
        ServiceReply::Answered { status: 404, .. } => {
            return Err(format!("No order {} is in today's order book.", id));
        }
        ServiceReply::AccountOff => return Err(ACCOUNT_OFF.into()),
        ServiceReply::Answered { .. } | ServiceReply::NoAnswer(_) => return Err(unread()),
    };
    if !body["data"].is_object() {
        return Err(unread());
    }
    Ok(Found {
        state: OrderState::of_row(&body["data"]),
        sandbox: body["mode"] == "analyze",
    })
}
