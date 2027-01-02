//! A chat's turn on an engine: what is checked before the question leaves,
//! and what the turn is started with. Its answer is read in
//! `agent::run::engine`.
//!
//! An order an engine asks for is approved like any other model's, and the
//! engine is not kept waiting for it: its answer ends, and the trader's
//! answer starts it once more. By then the decision has been carried out, so
//! nothing that becomes of the engine changes what became of the order. What
//! it is told of that comes from the run's own record, never from the
//! engine's: here for a question that follows an approval nobody came back
//! from ([`EngineTurn::owed`]).

#[cfg(feature = "desktop")]
mod on_desktop;
#[cfg(feature = "desktop")]
pub use on_desktop::{prepare, EngineTurn};

/// A server runs no engine, so there is never such a turn.
#[cfg(not(feature = "desktop"))]
pub enum EngineTurn {}

/// Only a chat that ran on an engine in the desktop app is refused.
#[cfg(not(feature = "desktop"))]
pub async fn prepare(
    app: &std::sync::Arc<crate::state::AppState>,
    _: &crate::agent::contract::model::ResolvedModel,
    chat: i64,
    _: crate::agent::contract::tool::Surface,
    _: bool,
) -> Result<Option<EngineTurn>, crate::agent::reply::Refusal> {
    use super::pins;
    use crate::agent::reply::Refusal;
    use serde_json::json;
    let why = app.blocking(move |c| pins::refusal(&*c.sqlite.conn()?, chat, None));
    match why.await {
        Ok(None) => Ok(None),
        Ok(Some(why)) => Err(Refusal::new(409, why, Some(json!({"kind": "input"})))),
        Err(e) => {
            tracing::error!("What a chat runs on could not be read: {}", e);
            Err(Refusal::new(500, "Could not start the agent", None))
        }
    }
}
