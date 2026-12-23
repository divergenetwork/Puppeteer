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
pub const NAMES: [&str; 23] = [
    "create_puppet",
    "list_puppets",
    "get_puppet_arguments",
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
            "Make a puppet for the agent that calls this: an agent with no model, which does nothing of its own and only what the agent that made it has it do, through this tool. To everything else on the civilization it is an agent like any other: it is served tools, sent messages and asked for decisions. \
             `mode` is required, and is how it is kept running: `eager`, always, so that it is reached at any time and may begin a run of its own; or `lazy`, only while something holds it, as when it is sent a message, so that it is reached only during a run. \
             `tools` is the tools it is given, beside this one: each a tool template that exists on the civilization, by its id, 64 hex digits. This tool gives only the tool templates it is itself allowed, and one it is not allowed, or that does not exist, is this tool's error, and no puppet is made. `add_tool` and `remove_tool` change a puppet's tools afterwards. A puppet has 128 MiB of memory and 256 MiB of disk: `extra_memory` and `extra_disk` are bytes beyond those, 0 where absent, and cannot be changed afterwards. \
             Answers `template` and `index`, which together name the puppet to every tool here, as they name it on the civilization: the template is an id, and the index counts the agents of that template. Two puppets made with the same mode and extras are of one template, whatever tools each has; made with any of those different, they are of two. It answers also `mode`; `memory` and `disk`, what the puppet has in all, in bytes; and `tools`, the tool templates it was given.",
        ),
        tool::<tools::List>(
            "list_puppets",
            "The puppets the calling agent made, and no other agent's, as `puppets`, by `template` and by `index` in each: each with `template` and `index`, which together name it; `mode`, `eager` or `lazy`; `memory` and `disk`, in bytes; `created`; and `queued`, how many things it was handed are in its queue, for `read_messages` to read. \
             Each has also what the civilization says of it at this moment, where it said: `running`, whether its container is up; `in_run`, whether it is in a run; and `tools`, the tool templates it was given, by id, beside this tool. A puppet is deleted only while `in_run` is false. Where the puppet itself says it is in a run, over its stream to this tool, `run` is the kind of run: `chat`, `structured_decisions` or `autonomous`. \
             `template` lists only the puppets of that template. `count` is how many to answer at most, 50 where absent. `more_after` says there are more: ask again, with `template`, and `after` the last `index` answered. `before` asks for the page that ends just before one. `after` and `before` are taken only with `template`.",
        ),
        tool::<tools::One>(
            "get_puppet_arguments",
            "The arguments a puppet the calling agent made was made with, by its `template` and `index` as `list_puppets` gives them. Answers `arguments`: `puppeteer`, this tool as the puppet declares it. They are the template's, so every puppet of one template has the same. The tools a puppet was given are no argument: `list_puppets` states them.",
        ),
        tool::<tools::Tooling>(
            "add_tool",
            "Give a puppet the calling agent made a tool: `tool`, a tool template that exists on the civilization, by its id, 64 hex digits. `template` and `index` name the puppet, as `list_puppets` gives them. The puppet has the tool from then on, in a run or out of one: where it is running it is served the tool at once, and `list_tools` shows it. A tool it has already is left as it is. \
             This tool gives only the tool templates it is itself allowed: one it is not allowed, and one the civilization has no template of, are this tool's error, and nothing is done. Answers `added`, true.",
        ),
        tool::<tools::Tooling>(
            "remove_tool",
            "Take a tool from a puppet the calling agent made: `tool`, the tool template, by its id, as `list_puppets` states the ones the puppet was given. `template` and `index` name the puppet. The puppet has the tool no more, in a run or out of one. \
             A tool the puppet is in the middle of a call or a read into is not taken: that is this tool's error, and nothing is done until the call is answered. This tool itself is not one of them, and is never taken. Answers `removed`, true.",
        ),
        tool::<tools::One>(
            "delete_puppet",
            "Delete a puppet the calling agent made, by its `template` and `index` as `list_puppets` gives them: its container is stopped, an eager one's as a lazy one's, and it is gone from the civilization, with any tool that was its alone. It cannot be undone. \
             A puppet is deleted only while it is in no run: one that is in a run is this tool's error, and nothing is done. Answers `deleted`, true.",
        ),
        tool::<commands::Listing>(
            "list_tools",
            "The tools a puppet the calling agent made is served, as that puppet sees them: this tool and the tools it was given, each under the name it calls it by. `template` and `index` name the puppet, as `list_puppets` gives them. The puppet itself asks, so the answer is what an agent in its place is answered. \
             Answers what MCP answers: `tools`, each with its `name`, `description` and `inputSchema`, and `nextCursor` where there are more: ask again with `cursor` that. A puppet is reached only while its stream to this tool is open: an eager puppet's always is, and a lazy puppet's only while it is in a run. A list that changes afterwards is not told: ask again to have it.",
        ),
        tool::<commands::Calling>(
            "call_tool",
            "Have a puppet the calling agent made call one of the tools it is served: `name`, as `list_tools` gives it, with `arguments`, an object. `template` and `index` name the puppet. The puppet itself calls, so the tool called sees the puppet as its caller. \
             The puppet must be in a run, eager or lazy: one that is in none is this tool's error, and nothing is called. The call is said in that run as it is made, and the tool's response is said in it when it comes, so both are in the puppet's log as any agent's tool call is. Several calls may be made at once. \
             Answers the called tool's result, as MCP shapes it: `content`, `structuredContent` where it has one, and `isError`, true where the called tool itself refused or failed. A call that could not be made at all is this tool's error.",
        ),
        tool::<commands::Listing>(
            "list_resources",
            "The resources a puppet the calling agent made is served, as that puppet sees them. `template` and `index` name the puppet, as `list_puppets` gives them. Answers what MCP answers: `resources`, each with its `uri` and `name`, and `nextCursor` where there are more: ask again with `cursor` that. \
             A puppet is reached only while its stream to this tool is open: an eager puppet's always is, and a lazy puppet's only while it is in a run. A list that changes afterwards is not told: ask again to have it.",
        ),
        tool::<commands::Reading>(
            "read_resource",
            "Have a puppet the calling agent made read one of the resources it is served: `uri`, as `list_resources` gives it. `template` and `index` name the puppet. The puppet itself reads, so what serves the resource sees the puppet as its caller. Answers what MCP answers: `contents`. \
             A puppet is reached only while its stream to this tool is open: an eager puppet's always is, and a lazy puppet's only while it is in a run.",
        ),
        tool::<say::Text>(
            "send_text_content",
            "Have a puppet the calling agent made say `text` in the run it is in, as an agent says its answer. `template` and `index` name the puppet, as `list_puppets` gives them. It is in the puppet's log, and reaches whoever watches the run. A puppet that is in no run is this tool's error, and nothing is said. It does not end the run. Answers `sent`, true.",
        ),
        tool::<say::Text>(
            "send_reasoning",
            "Have a puppet the calling agent made say `text` in the run it is in as its reasoning, and not as its answer. `template` and `index` name the puppet. A puppet that is in no run is this tool's error, and nothing is said. Answers `sent`, true.",
        ),
        tool::<say::Media>(
            "send_image_content",
            "Have a puppet the calling agent made produce an image in the run it is in: `data`, its bytes in base64, and `mime_type`, as `image/png`. `template` and `index` name the puppet. A puppet that is in no run is this tool's error, and nothing is said. Answers `sent`, true.",
        ),
        tool::<say::Media>(
            "send_audio_content",
            "Have a puppet the calling agent made produce audio in the run it is in: `data`, its bytes in base64, and `mime_type`, as `audio/wav`. `template` and `index` name the puppet. A puppet that is in no run is this tool's error, and nothing is said. Answers `sent`, true.",
        ),
        tool::<say::Text>(
            "send_refusal",
            "Have a puppet the calling agent made say `text` in the run it is in as a refusal: that it will not do what it was asked. `template` and `index` name the puppet. A puppet that is in no run is this tool's error, and nothing is said. Answers `sent`, true.",
        ),
        tool::<say::Decision>(
            "send_structured_decision",
            "Have a puppet the calling agent made answer a structured decision it was handed, in the run it was handed it in. `template` and `index` name the puppet, and `key` the decision, as `read_messages` gives it. A run a decision started takes more decisions while it is open, each read with `read_messages`, and each is answered by its own key, in any order. It is said only as that answer: the puppet must be in a run of the kind `structured_decisions`, which `list_puppets` states, must have been handed that decision in it, and must not have answered it already. `decisions` has an answer for every question it was asked and for no other, by the question's `id`, each as probabilities from 0 to 1: a yes or no as `{\"noul\": 0.8}`, how likely yes is; a choice as `{\"probabilities\": {\"red\": 0.7, \"blue\": 0.3}}`, one for every option by its value; a score as `{\"probabilities\": [0.1, 0.2, 0.7]}`, one for every level in order. A choice's probabilities sum to 1, and a score's do. Answers that are not answers to those questions are this tool's error, with which question and why, and nothing is said. It does not end the run. Answers `sent`, true.",
        ),
        tool::<say::Notification>(
            "send_notification",
            "Have a puppet the calling agent made put a notification in the run it is in: `message`, any JSON, for whoever reads its log. It is never a fatal one, which would be the run's last word. `template` and `index` name the puppet. A puppet that is in no run is this tool's error, and nothing is said. Answers `sent`, true.",
        ),
        tool::<tools::One>(
            "end_run",
            "End the run a puppet the calling agent made is in. `template` and `index` name the puppet, as `list_puppets` gives them. A puppet ends no run itself: a run stays open, and the puppet in it, until this ends it. Whoever watches the run sees it end, and the puppet may then be deleted, be handed its next message, or begin a run of its own. A puppet that is in no run is this tool's error. Answers `ended`, true.",
        ),
        tool::<tools::One>(
            "start_autonomous_run",
            "Have an eager puppet the calling agent made begin a run of its own: a run nobody handed it anything for, in which it may then be had to say things and call tools. `template` and `index` name the puppet. A lazy puppet, and a puppet that is in a run already, are this tool's error, and the puppet is asked nothing. It answers when the puppet is in that run, and waits for as long as that takes, with no time limit. Where another run begins first, because a message or a decision reached the puppet before its own run did, or where the puppet could not ask for one, that is this tool's error: the puppet is in no run of its own, and `list_puppets` says what it is in. Answers `started`, true.",
        ),
        tool::<runs::Kill>(
            "kill_puppet",
            "Kill a puppet the calling agent made: its program ends where it stands, and its container with it, as an agent's that crashed. `template` and `index` name the puppet, as `list_puppets` gives them. It is not deleted: the civilization takes it as any agent whose container exited on its own, so an eager puppet is started again, new and in no run, and a lazy one stays down until it is next handed something. \
             A puppet that is in a run is killed only with `notification`, any JSON, which it says in that run as a fatal notification, the run's last word, for whoever reads its log; one killed in a run without it is this tool's error, and the puppet lives. A puppet that is in no run is killed only without `notification`; one killed in no run with it is this tool's error, and the puppet lives. \
             A puppet is reached only while its stream to this tool is open: an eager puppet's always is, and a lazy puppet's only while it is in a run. Answers `killed`, true, once the puppet has said it is dying.",
        ),
        tool::<read::Read>(
            "read_messages",
            "Read what a puppet the calling agent made was handed, from its queue. `template` and `index` name the puppet, as `list_puppets` gives them. Everything a puppet is handed is kept in its queue until it is read here: each message of a chat, each message that joins a run, and each structured decision. They are read first in, first out, each once: `count` is how many to read at most, 1 where absent. \
             Answers `messages`, each as it was handed: a message as `type` `chat` with its `content`, and a decision as `type` `structured_decisions` with its `content` and `questions`; each with its `key`, the sender's handle on it; `received`, when it came; and `in_run`, whether the puppet is still in the run it came in. Where it is, the puppet says the thing back in that run as it is read, which is where its log has it and what its sender is answered with first; what the puppet is then had to say there answers it, a decision's with `send_structured_decision`. Where it is not, that run is over and nothing said now answers it. It answers also `remaining`, how many the queue holds after these. \
             A queue is read whether or not the puppet is reached. The calling agent is told that a queue holds something by a message: `<Puppeteer>`, a line for each puppet as `Puppet {template}.{index} has {n} messages in its queue`, and `</Puppeteer>`; at most one every 60 seconds, and none while it is muted with `mute`.",
        ),
        tool::<notices::Mute>(
            "mute",
            "Hold back the messages this tool sends the calling agent to tell it that its puppets' queues hold something, for `seconds` from now: from 1 to 86400, which is 24 hours. Nothing is lost: the queues keep what comes and are read with `read_messages` all the same, and what came meanwhile is told in one message when the mute ends. Muting again during a mute takes its place: the mute then ends when the newer says, sooner or later than the older. Answers `muted`, true, and `until`, when the mute ends, in seconds since 1970.",
        ),
        tool::<notices::Unmute>(
            "unmute",
            "End the calling agent's mute now: what came into its puppets' queues meanwhile is told in one message, no sooner than 60 seconds after the last one. An agent that is not muted is left as it is. It takes no parameters. Answers `muted`, false.",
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
            "get_puppet_arguments" => tools::arguments(state, caller::agent(meta)?, parameters(arguments)?).await?,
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
