//! Who is calling a tool: the civilization's word for it.
//!
//! The civilization stamps every MCP request it routes with its caller, in
//! the request's `_meta`, and writes over whatever was there: an agent
//! cannot say it is another. A puppet is the agent's that made it, and
//! this is where that agent is read.

use axum::http::HeaderMap;
use diverge_sdk::shared::mcp::attestation::{self, Caller};
use rmcp::RoleServer;
use rmcp::model::{CallToolRequestParams, MetaObject};
use rmcp::service::RequestContext;

use crate::puppets::Owner;

/// The `_meta` the civilization stamped, of a call and its context. rmcp
/// moves a request's `_meta` into the context before the handler
/// runs, so that is where it is, unless only the request has it.
pub fn meta<'a>(request: &'a CallToolRequestParams, context: &'a RequestContext<RoleServer>) -> &'a MetaObject {
    let stamped = |meta: &MetaObject| meta.0.contains_key(diverge_sdk::shared::mcp::KEY);
    match request.meta.as_ref() {
        Some(meta) if !stamped(&context.meta.0) && stamped(&meta.0) => &meta.0,
        _ => &context.meta.0,
    }
}

/// The agent that is calling, by its template and its number, or why
/// the caller is none: a puppet is an agent's, and a person or a tool
/// that calls is none to have one.
pub fn agent(meta: &MetaObject) -> Result<Owner, String> {
    match attestation::request(meta) {
        Ok(Caller::Agent(agent)) => Ok(Owner { template: agent.key.template, index: agent.key.index }),
        Ok(_) => Err("a puppet is an agent's: this tool is called by the agent the puppet is for, and the caller is no agent".to_string()),
        Err(error) => Err(format!("the civilization did not say who is calling, so there is no agent to have a puppet: {error}")),
    }
}

/// The puppet that is opening its stream, by its template, its number
/// and its name, from the header the civilization stamps an API request with in
/// place of anything the caller sent. A request with no stamp, one
/// that does not read, and a caller that is no agent are all refused.
pub fn puppet(headers: &HeaderMap) -> Result<(String, u64, Option<String>), String> {
    let stamp = headers.get(diverge_sdk::shared::mcp::KEY).ok_or_else(|| "the request carries no caller".to_string())?;
    let text = stamp.to_str().map_err(|error| error.to_string())?;
    match serde_json::from_str::<Caller>(text) {
        Ok(Caller::Agent(agent)) => Ok((agent.key.template, agent.key.index, agent.key.name)),
        Ok(_) => Err("only a puppet opens a stream here, and the caller is no agent".to_string()),
        Err(error) => Err(format!("the request's caller does not read: {error}")),
    }
}
