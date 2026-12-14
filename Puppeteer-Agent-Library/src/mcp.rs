//! The MCP commands, made as the puppet.
//!
//! The proxy beside the program is one MCP server that serves the
//! puppet every tool it has: the ones its record lists and the one it
//! depends on, the Puppeteer tool among them. A command's `params`
//! are passed to it as they came, and what it answers is passed back
//! as it came. A tool that refuses or fails answers so in its result;
//! an error here is an exchange that could not be made at all.

use std::fmt::Display;

use diverge_sdk::container_proxy::inside::Client;
use rmcp::model::{CallToolRequestParams, PaginatedRequestParams, ReadResourceRequestParams};
use serde::Serialize;
use serde_json::Value;

/// What an exchange answered, as a command's answer carries it.
fn passed<T: Serialize, E: Display>(answered: Result<T, E>) -> Result<Value, String> {
    serde_json::to_value(answered.map_err(|error| error.to_string())?).map_err(|error| error.to_string())
}

/// MCP `tools/list`: one page of the tools the puppet is served.
pub async fn list_tools(client: &Client, params: Option<PaginatedRequestParams>) -> Result<Value, String> {
    passed(client.mcp_list_tools(params).await)
}

/// MCP `tools/call`: one tool, called.
pub async fn call_tool(client: &Client, params: CallToolRequestParams) -> Result<Value, String> {
    passed(client.mcp_call_tool(params).await)
}

/// MCP `resources/list`: one page of the resources the puppet is
/// served.
pub async fn list_resources(client: &Client, params: Option<PaginatedRequestParams>) -> Result<Value, String> {
    passed(client.mcp_list_resources(params).await)
}

/// MCP `resources/read`: one resource, read.
pub async fn read_resource(client: &Client, params: ReadResourceRequestParams) -> Result<Value, String> {
    passed(client.mcp_read_resource(params).await)
}
