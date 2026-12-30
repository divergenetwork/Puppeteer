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
use crate::{NAME, caller, commands, notices, read, runs, say, tools};

/// Every tool's name, in the order they are listed.
pub const NAMES: [&str; 22] = [
    "create_puppet",
    "list_puppets",
    "add_tool",
    "remove_tool",
    "delete_puppet",
    "list_tools",
    "call_tool",
    "list_resources",
    "read_resource",
    "send_text_content",
    "send_reasoning",
    "send_image_content",
    "send_audio_content",
    "send_refusal",
    "send_structured_decision",
    "send_notification",
    "end_run",
    "start_autonomous_run",
    "kill_puppet",
    "read_messages",
    "mute",
    "unmute",
];

/// Every tool, as `tools/list` states them.
pub fn all() -> Vec<Tool> {
    vec![
        tool::<tools::Create>(
            "create_puppet",
            "Make a puppet: an agent with no model, which does nothing of its own and only what you have it do through this tool. To everyone else it is an agent like any other: it has tools, is sent messages and is asked for decisions. `mode` is `eager`, kept running, so it is always reached and can begin a run of its own; or `lazy`, running only while something holds it, so it is reached only during a run. Answers `template` and `index`, which name the puppet to every tool here. Where a tool cannot be given, no puppet is made. The extras cannot be changed later; the tools can, with `add_tool` and `remove_tool`.",
        ),
        tool::<tools::List>(
            "list_puppets",
            "Your puppets, by `template` and `index`: each with its `mode`, `memory`, `disk`, `created`, and `queued`, how many things wait for `read_messages`; and, as they are now, `running`, `in_run`, `tools`, the tool templates given to it, and `run`, the kind of run it is in: `chat`, `structured_decisions` or `autonomous`. `live_error` is there where the present state could not be read, and `notices_error` where you could not be told of a queue, each saying why. Where `more_after` is true, ask again with `template` and `after` the last `index`.",
        ),
        tool::<tools::Give>(
            "add_tool",
            "Give a puppet a tool, by the id of a tool template that is on the civilization, in a run or out of one. A puppet that is running has it at once. One it has already is left as it is.",
        ),
        tool::<tools::Tooling>(
            "remove_tool",
            "Take a tool from a puppet, in a run or out of one. The tool keeps its data, and has it still where the puppet is given it again. One the puppet is in the middle of calling is not taken.",
        ),
        tool::<tools::Delete>(
            "delete_puppet",
            "Delete a puppet, with every tool that is its alone and their data. It cannot be undone. A puppet in a run is not deleted: end its run first.",
        ),
        tool::<commands::Listing>(
            "list_tools",
            "The tools a puppet is served, as the puppet sees them, as MCP answers: `tools`, and `nextCursor` where there are more. A lazy puppet answers only while it is in a run.",
        ),
        tool::<commands::Calling>(
            "call_tool",
            "Have a puppet call one of its tools. The puppet itself calls, so the tool sees the puppet as its caller. It must be in a run, and the call and its response are said in that run. Answers the tool's own result.",
        ),
        tool::<commands::Listing>(
            "list_resources",
            "The resources a puppet is served, as the puppet sees them, as MCP answers: `resources`, and `nextCursor` where there are more. A lazy puppet answers only while it is in a run.",
        ),
        tool::<commands::Reading>(
            "read_resource",
            "Have a puppet read one of its resources, as MCP answers: `contents`. A lazy puppet reads only while it is in a run.",
        ),
        tool::<say::Text>(
            "send_text_content",
            "Have a puppet say text as its answer, in the run it is in. It must be in a run, and the run does not end by it.",
        ),
        tool::<say::Text>(
            "send_reasoning",
            "Have a puppet say text as its reasoning, in the run it is in.",
        ),
        tool::<say::Media>(
            "send_image_content",
            "Have a puppet produce an image, in the run it is in.",
        ),
        tool::<say::Media>(
            "send_audio_content",
            "Have a puppet produce audio, in the run it is in.",
        ),
        tool::<say::Text>(
            "send_refusal",
            "Have a puppet say, in the run it is in, that it will not do what it was asked.",
        ),
        tool::<say::Decision>(
            "send_structured_decision",
            "Have a puppet answer a structured decision it was handed, in the run it was handed it in, once. `key` is the decision's, as `read_messages` gives it. A decision's run takes more decisions while it is open, each answered by its own key, in any order. Answers that do not fit the questions are refused, with why, and nothing is said. The run does not end by it.",
        ),
        tool::<say::Notification>(
            "send_notification",
            "Have a puppet put a note in the run it is in, for whoever reads its log.",
        ),
        tool::<tools::One>(
            "end_run",
            "End the run a puppet is in. A run stays open until you end it, and whoever sent the puppet something waits until then.",
        ),
        tool::<tools::One>(
            "start_autonomous_run",
            "Have an eager puppet that is in no run begin one of its own, in which it can say things and call tools. Answers once it is in that run, however long that takes. Where a message or a decision reaches the puppet first, that run begins instead, and this is an error.",
        ),
        tool::<runs::Kill>(
            "kill_puppet",
            "End a puppet's program where it stands, as a crash does. It is not deleted: an eager puppet is started again, in no run, and a lazy one stays down until it is next handed something. A lazy puppet is reached only while it is in a run.",
        ),
        tool::<read::Read>(
            "read_messages",
            "Read what a puppet was handed, from its queue: first in, first out, each once. Everything it is handed waits there until you read it. Each of `messages` is a message, `type` `chat`, with its `content`; or a decision, `type` `structured_decisions`, with its `content` and `questions`. Each has its `key`, `received`, and `in_run`, whether the puppet is still in the run it came in: where it is, what the puppet is then had to say there answers it, and where it is not, nothing does. `remaining` is how many are left. You are told that a queue holds something by a message, at most once every 60 seconds, unless you `mute` it.",
        ),
        tool::<notices::Mute>(
            "mute",
            "Hold back the messages that tell you of your puppets' queues. Nothing is lost: what comes meanwhile is told in one message when the mute ends. A new mute replaces the one before. Answers `until`, in seconds since 1970.",
        ),
        tool::<notices::Unmute>(
            "unmute",
            "End your mute now.",
        ),
    ]
}

/// Call the tool `name` with `arguments`. `meta` is what the civilization
/// stamped the call with, which says who is calling: a puppet is the
/// calling agent's. A tool's own failure is its error result, for the
/// agent to read.
async fn call(state: &Shared, name: &str, arguments: JsonObject, meta: &MetaObject) -> CallToolResult {
    let outcome: Result<Value, String> = async {
        Ok(match name {
            "create_puppet" => tools::create(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "list_puppets" => tools::list(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "add_tool" => tools::add_tool(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "remove_tool" => tools::remove_tool(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "delete_puppet" => tools::delete(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "list_tools" => commands::list_tools(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "call_tool" => commands::call_tool(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "list_resources" => commands::list_resources(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "read_resource" => commands::read_resource(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "send_text_content" => say::text_content(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "send_reasoning" => say::reasoning(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "send_image_content" => say::image_content(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "send_audio_content" => say::audio_content(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "send_refusal" => say::refusal(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "send_structured_decision" => say::structured_decision(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "send_notification" => say::notification(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "end_run" => runs::end(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "start_autonomous_run" => runs::start_autonomous(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "kill_puppet" => runs::kill(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "read_messages" => read::read_messages(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "mute" => notices::mute(state, caller::agent(meta)?, parameters(arguments)?).await?,
            "unmute" => notices::unmute(state, caller::agent(meta)?, parameters(arguments)?).await?,
            _ => return Err(format!("there is no tool named {name}")),
        })
    }
    .await;
    match outcome {
        Ok(value) => CallToolResult::structured(value),
        Err(why) => CallToolResult::error(vec![ContentBlock::text(why)]),
    }
}

/// A tool, its input schema the JSON Schema of its parameters. What the
/// schema says of itself is left out: every agent that has this tool reads
/// all of this, and the description says it already.
fn tool<P: JsonSchema>(name: &'static str, description: &'static str) -> Tool {
    let mut schema = serde_json::to_value(schemars::schema_for!(P)).ok().and_then(|value| value.as_object().cloned()).unwrap_or_default();
    for member in ["$schema", "title", "description"] {
        schema.remove(member);
    }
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
