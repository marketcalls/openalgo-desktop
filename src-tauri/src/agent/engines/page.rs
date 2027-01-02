//! The Engines page of Agent settings (the web's `/agent/api/engines`): what
//! was found of each engine, its safety test, a program's path and its models.
//! On a server it says where engines run, and does nothing.

#[cfg(feature = "desktop")]
mod commands;
#[cfg(feature = "desktop")]
mod on_desktop;
#[cfg(feature = "desktop")]
mod snapshot;
#[cfg(feature = "desktop")]
pub use on_desktop::{add_model, change, check_again, list, set_up, test};

#[cfg(not(feature = "desktop"))]
pub use on_server::{add_model, change, check_again, list, set_up, test};

#[cfg(not(feature = "desktop"))]
mod on_server {
    use crate::agent::chat::Caller;
    use crate::agent::engines::DESKTOP_ONLY;
    use crate::agent::reply::Refusal;
    use crate::state::AppState;
    use serde_json::{json, Map, Value};
    use std::sync::Arc;

    type Body = Map<String, Value>;

    fn not_here() -> Result<Value, Refusal> {
        Err(Refusal::bad_request(DESKTOP_ONLY))
    }

    pub async fn list(_: &Arc<AppState>, _: bool) -> Result<Value, Refusal> {
        let listing = json!({
            "engines": [], "refreshing": false, "run_as": null, "docker": null,
            "command_shell": "sh", "not_here": DESKTOP_ONLY, "elsewhere": null,
        });
        Ok(json!({"status": "success", "data": listing}))
    }

    pub async fn check_again(_: &Arc<AppState>) -> Result<Value, Refusal> {
        not_here()
    }

    pub async fn change(_: &Arc<AppState>, _: bool, _: &str, _: &Body) -> Result<Value, Refusal> {
        not_here()
    }

    pub async fn test(
        _: &Arc<AppState>,
        _: bool,
        _: &Caller,
        _: &str,
        _: &Body,
    ) -> Result<Value, Refusal> {
        not_here()
    }

    pub async fn set_up(
        _: &Arc<AppState>,
        _: bool,
        _: &Caller,
        _: &str,
        _: &Body,
    ) -> Result<Value, Refusal> {
        not_here()
    }

    pub async fn add_model(_: &Arc<AppState>, _: &str, _: &Body) -> Result<Value, Refusal> {
        not_here()
    }
}

#[cfg(all(test, not(feature = "desktop")))]
mod tests;
