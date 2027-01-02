//! External data (the web's `test/test_agent_mcp.py`): the client against a
//! scripted server behind the transport seam ([`client`]), what may be sent
//! twice ([`once`]), the toolkit, the switch, the prompt section and the
//! taint boundary ([`toolkit`]), and the real HTTP transport against a local
//! fake MCP server built from rmcp's own model types ([`http`]).
//!
//! The connectors themselves (the web's `test_agent_mcp_connectors.py` and
//! `test_agent_mcp_tool_names.py`): the rules on names, addresses, headers,
//! modules and a server's own words ([`rules`]), saving, testing, switching
//! and using them ([`connectors`]), what their tools may do without the
//! trader ([`permissions`]), what the trader reads before allowing one
//! ([`shown`]), the request sent after they approved it ([`action`]), a call
//! too long to send without one ([`long_calls`]), the tools a connector keeps
//! for its own page ([`apps`]), that page itself ([`pages`]) and what stays of the settings when a
//! connector is written again ([`kept`]);
//! [`desk`] is what these share. Signing in to one in the browser
//! ([`sign_in`]) and the access in use ([`renewal`]) go through a service on
//! this computer ([`service`]). What an answer shows in the chat is in
//! [`media`], and whose an order is that a tool places here in [`placed`].
//! Nothing here touches the network.

mod action;
mod apps;
mod client;
mod connectors;
mod desk;
mod http;
mod kept;
mod long_calls;
mod media;
mod once;
mod pages;
mod permissions;
mod placed;
mod queries;
mod renewal;
mod rules;
mod service;
mod shown;
mod sign_in;
mod toolkit;
mod views;

use super::client::McpClient;
use super::registry::McpServerSpec;
use super::testing::{FakeClock, FakeServer, Keyless, Seam};
use std::sync::Arc;

/// A client for `spec` on a fresh scripted server and clock.
pub(super) fn client_for(spec: McpServerSpec) -> (Keyless, Arc<FakeServer>, Arc<FakeClock>) {
    let server = Arc::new(FakeServer::default());
    let clock = Arc::new(FakeClock::default());
    let client = McpClient::new(
        Arc::new(spec),
        Arc::new(Seam(server.clone())),
        clock.clone(),
    );
    (Keyless(client), server, clock)
}
