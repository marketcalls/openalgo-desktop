//! What a connector's own page in the chat asks its server (MCP Apps): the
//! page itself, what it reads, and its tool calls.
//!
//! SECURITY: [`McpClient::call_for_page`] is the only way a page's call
//! reaches the server. It holds the tool to what the server lists and the
//! trader set at that moment, so nothing above it can let a page call more:
//! only a tool listed for a page, by its name one a connector may offer, and
//! one that is blocked never.

use super::{McpClient, ToolResult};
use crate::agent::mcp::apps::{
    self,
    page::{self, Page, Unreadable},
};
use crate::agent::mcp::errors::McpError;
use crate::agent::mcp::headers::Credentials;
use crate::agent::mcp::permissions::Permission;
use serde_json::{json, Map, Value};
use tokio_util::sync::CancellationToken;

/// The methods that read what a server keeps for its pages.
pub(super) const RESOURCES: &str = "resources/";
const READ: &str = "resources/read";
const LIST: &str = "resources/list";

impl McpClient {
    /// The page at a tool's `ui://` address, or why the server sent none that
    /// can be shown.
    pub async fn read_page(
        &self,
        credentials: &Credentials,
        uri: &str,
    ) -> Result<Result<Page, Unreadable>, McpError> {
        let mut page = match page::read(&self.read_resource(credentials, uri).await?, uri) {
            Ok(page) => page,
            Err(why) => return Ok(Err(why)),
        };
        if page.declared.is_none() {
            // Said on its entry in the list instead. A server without a list
            // has a page that declares nothing.
            let listed = self.list_resources(credentials, None).await;
            page.declared = listed.ok().and_then(|answer| page::listed(&answer, uri));
        }
        Ok(Ok(page))
    }

    pub async fn read_resource(
        &self,
        credentials: &Credentials,
        uri: &str,
    ) -> Result<Value, McpError> {
        self.operation(READ, json!({ "uri": uri }), credentials, false, None)
            .await
    }

    /// What the server lists from `cursor` on.
    pub async fn list_resources(
        &self,
        credentials: &Credentials,
        cursor: Option<&str>,
    ) -> Result<Value, McpError> {
        let params = cursor.map_or_else(|| json!({}), |cursor| json!({ "cursor": cursor }));
        self.operation(LIST, params, credentials, false, None).await
    }

    /// Call one tool for the connector's own page. Without `approved` the
    /// trader has to allow the tool; with it, they approved this one request
    /// and it is sent one time.
    pub async fn call_for_page(
        &self,
        credentials: &Credentials,
        name: &str,
        arguments: &Map<String, Value>,
        approved: Option<&CancellationToken>,
    ) -> Result<ToolResult, McpError> {
        let listed = self.list(credentials, false).await?;
        let tool = listed.named(name).filter(|tool| apps::visibility(tool).app);
        let may = match tool.map(|tool| self.spec.standing(tool).permission) {
            Some(Permission::Allow) => true,
            Some(Permission::Ask) => approved.is_some(),
            Some(Permission::Block) | None => false,
        };
        if !may {
            return Err(self.not_offered(name));
        }
        self.called(credentials, name, arguments, approved).await
    }
}
