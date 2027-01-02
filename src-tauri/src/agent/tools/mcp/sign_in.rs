//! A connector the trader has to sign in to (the web's `_sign_in_card`):
//! the card that signs them in from the chat, and what the model is told to
//! do meanwhile. Nothing was sent to the connector.

use crate::agent::contract::tool::ToolCtx;
use crate::agent::contract::viz::SIGN_IN_KIND;
use crate::agent::mcp::registry::McpServerSpec;
use serde_json::{json, Map, Value};

/// What the model does next. Draws the card, one in an answer for each
/// connector, where the surface shows cards.
pub(super) fn next_step(ctx: &ToolCtx, spec: &McpServerSpec, expired: bool) -> String {
    let title = &spec.title;
    let shown = ctx.viz.is_present();
    if ctx.viz.claim_card(format!("sign-in:{}", spec.key)) {
        ctx.viz.emit(
            "mcp",
            SIGN_IN_KIND,
            card(spec, expired),
            title,
            "connectors",
        );
    }
    let then =
        "Do not call this server again this turn, and answer from the broker tools where you can.";
    match (expired, shown) {
        (true, true) => format!("Tell the operator OpenAlgo lost access to {title} and they need to reconnect it on the connector's page in Agent settings, which the chat links to. {then}"),
        (true, false) => format!("Tell the operator OpenAlgo lost access to {title} and they need to reconnect it on the connector's page in Agent settings. {then}"),
        (false, true) => format!("Tell the operator {title} needs them to sign in: the chat shows a card for it, and the connector's page in Agent settings has the button. Once they have, they can ask again. {then}"),
        (false, false) => format!("Tell the operator {title} needs them to sign in: the connector's page in Agent settings has the button. Once they have, they can ask again. {then}"),
    }
}

fn card(spec: &McpServerSpec, expired: bool) -> Map<String, Value> {
    let card = json!({
        "key": spec.key,
        "title": spec.title,
        "state": if expired { "expired" } else { "needs_sign_in" },
        "page": format!("/agent/config/connectors/custom/{}", spec.key),
    });
    card.as_object().cloned().unwrap_or_default()
}
