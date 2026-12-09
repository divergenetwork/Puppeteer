//! The MCP server at `/mcp`: the tools an agent calls.
//!
//! To add a tool: a parameters type, an entry in [`NAMES`] and in
//! [`all`], and an arm in [`call`].

use std::sync::Arc;

use rmcp::model::{CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation, JsonObject, ListToolsResult, MetaObject, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::state::Shared;
use crate::{NAME, caller, tools};

/// Every tool's name, in the order they are listed.
pub const NAMES: [&str; 4] = ["create_puppet", "list_puppets", "get_puppet_arguments", "delete_puppet"];

/// Every tool, as `tools/list` states them.
pub fn all() -> Vec<Tool> {
    vec![
        tool::<tools::Create>(
            "create_puppet",
            "Make a puppet for the agent that calls this: an agent with no model, which does nothing of its own and only what the agent that made it has it do, through this tool. To everything else on the daemon it is an agent like any other: it is served tools, sent messages and asked for decisions. \
             `mode` is required, and is how it is kept running: `eager`, always, so that it is reached at any time and may begin a run of its own; or `lazy`, only while something holds it, as when it is sent a message, so that it is reached only during a run. \
             `dependencies` is the tools it depends on, each a dependency template; the daemon deploys them for it and serves them to it. A puppet has 128 MiB of memory and 256 MiB of disk: `extra_memory` and `extra_disk` are bytes beyond those, 0 where absent. None of these can be changed afterwards. \
             Answers `template` and `index`, which together name the puppet to every tool here, as they name it on the daemon: the template is an id, and the index counts the agents of that template. Two puppets made with the same mode, dependencies and extras are of one template, and share any tool among them that is shared by template; made with any of them different, they are of two. It answers also `mode`, and `memory` and `disk`, what the puppet has in all, in bytes.",
        ),
        tool::<tools::List>(
            "list_puppets",
            "The puppets the calling agent made, and no other agent's, as `puppets`, by `template` and by `index` in each: each with `template` and `index`, which together name it; `mode`, `eager` or `lazy`; `memory` and `disk`, in bytes; `dependencies`, the tools it depends on beside this one, each a dependency template as it was given; and `created`. \
             Each has also what the daemon says of it at this moment, where it said: `running`, whether its container is up, and `in_run`, whether it is in a run. A puppet is deleted only while `in_run` is false. \
             `template` lists only the puppets of that template. `count` is how many to answer at most, 50 where absent. `more_after` says there are more: ask again, with `template`, and `after` the last `index` answered. `before` asks for the page that ends just before one. `after` and `before` are taken only with `template`.",
        ),
        tool::<tools::One>(
            "get_puppet_arguments",
            "The arguments a puppet the calling agent made was made with, by its `template` and `index` as `list_puppets` gives them. Answers `arguments`, the whole of them: `puppeteer`, this tool as the puppet declares it, which `list_puppets` leaves out, and `dependencies`, the tools it depends on beside. They are the template's, so every puppet of one template has the same.",
        ),
        tool::<tools::One>(
            "delete_puppet",
            "Delete a puppet the calling agent made, by its `template` and `index` as `list_puppets` gives them: its container is stopped, an eager one's as a lazy one's, and it is gone from the daemon, with any tool that was its alone. It cannot be undone. \
             A puppet is deleted only while it is in no run: one that is in a run is this tool's error, and nothing is done. Answers `deleted`, true.",
        ),
    ]
}

/// Call the tool `name` with `arguments`. `meta` is what the daemon
/// stamped the call with, which says who is calling: a puppet is the
/// calling agent's. A tool's own failure is its error result, for the
/// agent to read.
async fn call(state: &Shared, name: &str, arguments: JsonObject, meta: &MetaObject) -> CallToolResult {
    let outcome: Result<Value, String> = async {
        Ok(match name {
            "create_puppet" => tools::create(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "list_puppets" => tools::list(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "get_puppet_arguments" => tools::arguments(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "delete_puppet" => tools::delete(state, caller::agent(meta)?, parameters(arguments)?).await?,
            _ => return Err(format!("there is no tool named {name}")),
        })
    }
    .await;
    match outcome {
        Ok(value) => CallToolResult::structured(value),
        Err(why) => CallToolResult::error(vec![ContentBlock::text(why)]),
    }
}

/// A tool, its input schema the JSON Schema of its parameters.
fn tool<P: JsonSchema>(name: &'static str, description: &'static str) -> Tool {
    let schema = serde_json::to_value(schemars::schema_for!(P)).ok().and_then(|value| value.as_object().cloned()).unwrap_or_default();
    Tool::new(name, description, Arc::new(schema))
}

/// The call's arguments, read as the tool's parameters.
fn parameters<P: DeserializeOwned>(arguments: JsonObject) -> Result<P, String> {
    serde_json::from_value(Value::Object(arguments)).map_err(|error| format!("the parameters are not what this tool takes: {error}"))
}

/// The MCP server: one for each session the proxy opens, all sharing
/// the container's state.
#[derive(Clone)]
pub struct Server(pub Shared);

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_server_info(Implementation::new(NAME, env!("CARGO_PKG_VERSION")))
    }

    async fn list_tools(&self, _request: Option<PaginatedRequestParams>, _context: RequestContext<RoleServer>) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(all()))
    }

    async fn call_tool(&self, request: CallToolRequestParams, context: RequestContext<RoleServer>) -> Result<CallToolResponse, ErrorData> {
        if !NAMES.contains(&request.name.as_ref()) {
            return Err(ErrorData::invalid_params(format!("there is no tool named {}", request.name), None));
        }
        let meta = caller::meta(&request, &context).clone();
        Ok(CallToolResponse::from(call(&self.0, &request.name, request.arguments.unwrap_or_default(), &meta).await))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_is_a_tool_and_no_description_breaks_a_line() {
        let tools = all();
        assert_eq!(tools.iter().map(|tool| tool.name.as_ref()).collect::<Vec<_>>(), NAMES);
        for tool in &tools {
            let description = tool.description.as_deref().unwrap_or_default();
            assert!(!description.is_empty() && !description.contains('\n') && !description.contains("  "), "{}: {description:?}", tool.name);
        }
    }
}
