//! `list_tools`, `call_tool`, `list_resources` and `read_resource`:
//! an MCP exchange made as a puppet of the calling agent's own.
//!
//! The puppet's own program makes each exchange, with the tools it is
//! served, when this tool tells it to over its stream: see
//! [`link`](crate::link). So whatever is asked sees the puppet as its
//! caller.
//!
//! The rules:
//!
//! 1. **An agent reaches only its own puppets**: see
//!    [`puppets`](crate::puppets).
//! 2. **A puppet is reached only while its stream is open.** The
//!    eager puppet holds its stream always. The lazy one holds it only
//!    while it is in a run.
//! 3. **`call_tool` is made only in a run**, of either puppet, and is
//!    said in it: the call, as a chunk of the run, when it is made;
//!    and the tool's response, as another, when it comes. The two
//!    carry one id. A call that could not be made at all is said as a
//!    notification in the response's place.
//! 4. **MCP's own shapes pass through**: what is answered is what the
//!    exchange answered, as MCP shapes it.
//! 5. **Any number are made at once.** Each waits for its own answer.
//! 6. **A list that changes is not told.** A tool that says its tools
//!    or its resources changed is heard by nobody here: the list is
//!    asked for again to have it.

use std::hash::{BuildHasher as _, Hasher as _};
use std::sync::Arc;

use diverge_sdk::provider::endpoints::containers::agents::run::server::response::{AgenticLoopChunk, AssistantToolCallChunk, NotificationChunk, ToolResponseChunk};
use puppeteer_agent_library::protocol::Down;
use rmcp::model::{CallToolRequestParams, CallToolResult, JsonObject};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::link::Link;
use crate::puppets::Owner;
use crate::state::Shared;

/// The parameters of `list_tools` and of `list_resources`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Listing {
    /// The puppet's template, by its id, as `list_puppets` gives it.
    pub template: String,
    /// The puppet's number among the agents of that template.
    pub index: u64,
    /// Where the page asked for begins: the `nextCursor` of the
    /// answer before it. Absent, the first page.
    #[serde(default)]
    pub cursor: Option<String>,
}

/// `call_tool`'s parameters.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Calling {
    /// The puppet's template, by its id, as `list_puppets` gives it.
    pub template: String,
    /// The puppet's number among the agents of that template.
    pub index: u64,
    /// The tool to call, by the name the puppet is served it under, as
    /// `list_tools` gives it.
    pub name: String,
    /// The tool's arguments, an object. Absent, none.
    #[serde(default)]
    pub arguments: Option<JsonObject>,
}

/// `read_resource`'s parameters.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Reading {
    /// The puppet's template, by its id, as `list_puppets` gives it.
    pub template: String,
    /// The puppet's number among the agents of that template.
    pub index: u64,
    /// The resource to read, by its URI, as `list_resources` gives it.
    pub uri: String,
}

/// The stream of the calling agent's puppet: rules 1 and 2.
pub(crate) async fn reached(state: &Shared, owner: &Owner, template: &str, index: u64) -> Result<Arc<Link>, String> {
    let template = template.trim();
    let kept = state.store.one(&state.client, owner, template, index).await?.ok_or_else(|| format!("this agent has no puppet {index} of the template {template}: `list_puppets` lists the ones it has"))?;
    state.links.of(&(kept.template.clone(), index)).ok_or_else(|| {
        format!("the puppet {index} of the template {template} has no stream open to this tool, so nothing can be asked of it: a lazy puppet is reached only while it is in a run, and an eager one once it has started")
    })
}

/// The page asked for, as MCP's own parameters.
fn page(cursor: Option<String>) -> Result<Option<rmcp::model::PaginatedRequestParams>, String> {
    cursor.map(|cursor| serde_json::from_value(json!({ "cursor": cursor })).map_err(|error| error.to_string())).transpose()
}

/// `list_tools`: one page of the tools the puppet is served, as MCP
/// answers it: `tools`, and `nextCursor` where there are more.
pub async fn list_tools(state: &Shared, owner: Owner, parameters: Listing) -> Result<Value, String> {
    let link = reached(state, &owner, &parameters.template, parameters.index).await?;
    let params = page(parameters.cursor)?;
    link.command(|id| Down::ListTools { id, params }).await
}

/// `list_resources`: one page of the resources the puppet is served,
/// as MCP answers it: `resources`, and `nextCursor` where there are
/// more.
pub async fn list_resources(state: &Shared, owner: Owner, parameters: Listing) -> Result<Value, String> {
    let link = reached(state, &owner, &parameters.template, parameters.index).await?;
    let params = page(parameters.cursor)?;
    link.command(|id| Down::ListResources { id, params }).await
}

/// `read_resource`: one resource the puppet is served, read, as MCP
/// answers it: `contents`.
pub async fn read_resource(state: &Shared, owner: Owner, parameters: Reading) -> Result<Value, String> {
    let link = reached(state, &owner, &parameters.template, parameters.index).await?;
    let params = serde_json::from_value(json!({ "uri": parameters.uri })).map_err(|error| error.to_string())?;
    link.command(|id| Down::ReadResource { id, params }).await
}

/// An id for one call, which no other call in the run has: what ties
/// the call's chunk to its response's.
fn call_id() -> String {
    let chance = || std::collections::hash_map::RandomState::new().build_hasher().finish() as u32;
    format!("call-{:08x}{:08x}", chance(), chance())
}

/// The call, as the chunk the puppet says of it: rule 3.
fn called(id: &str, name: &str, arguments: Option<&JsonObject>) -> AgenticLoopChunk {
    AgenticLoopChunk::AssistantToolCall(AssistantToolCallChunk { r#type: Default::default(), parent_tool_call_id: None, id: id.to_string(), meta: None, name: name.to_string(), arguments: arguments.map(|arguments| Value::Object(arguments.clone()).to_string()) })
}

/// What came of the call, as the chunk the puppet says of it: the
/// tool's response, or, for a call that could not be made, why not.
/// Rule 3.
fn responded(id: &str, name: &str, outcome: &Result<CallToolResult, String>) -> AgenticLoopChunk {
    match outcome {
        Ok(result) => AgenticLoopChunk::ToolResponse(ToolResponseChunk { r#type: Default::default(), parent_tool_call_id: None, id: id.to_string(), inner: result.clone() }),
        Err(why) => AgenticLoopChunk::Notification(NotificationChunk { r#type: Default::default(), is_fatal: false, message: json!({ "kind": "tool", "error": format!("the tool {name} could not be called: {why}") }), meta: None }),
    }
}

/// `call_tool`: one tool the puppet is served, called by the puppet,
/// in the run it is in.
///
/// The rules:
///
/// 1. A puppet that is in no run is this tool's error, and no call is
///    made.
/// 2. The call is said in the run first, and a call that cannot be
///    said is not made.
/// 3. The tool is called, and what came of it is said in the run when
///    it comes. A run that has ended by then is said nothing: the
///    call was made all the same.
/// 4. The answer is the tool's result, as MCP shapes it: `content`,
///    `structuredContent` where it has one, and `isError`, which is
///    the called tool's own refusal or failure. A call that could not
///    be made at all is this tool's error.
pub async fn call_tool(state: &Shared, owner: Owner, parameters: Calling) -> Result<Value, String> {
    let link = reached(state, &owner, &parameters.template, parameters.index).await?;
    call(&link, parameters).await
}

/// [`call_tool`], of the puppet whose stream is `link`.
async fn call(link: &Link, parameters: Calling) -> Result<Value, String> {
    // Rule 1.
    let Some(run) = link.run() else {
        return Err(format!("the puppet {} of the template {} is in no run, and a puppet calls a tool only in one: nothing was called", parameters.index, parameters.template.trim()));
    };
    let (call, name) = (call_id(), parameters.name);
    // Rule 2.
    let chunk = Box::new(called(&call, &name, parameters.arguments.as_ref()));
    link.command(|id| Down::Emit { id, run: run.clone(), chunk }).await.map_err(|why| format!("the call could not be said in the puppet's run, and was not made: {why}"))?;
    // Rule 3.
    let mut params = CallToolRequestParams::new(name.clone());
    params.arguments = parameters.arguments;
    let outcome = match link.command(|id| Down::CallTool { id, params }).await {
        Ok(answered) => serde_json::from_value::<CallToolResult>(answered.clone()).map(|result| (result, answered)).map_err(|error| format!("what the puppet answered is no tool result: {error}")),
        Err(why) => Err(why),
    };
    let chunk = Box::new(responded(&call, &name, &outcome.as_ref().map(|(result, _)| result.clone()).map_err(String::clone)));
    let _ = link.command(|id| Down::Emit { id, run, chunk }).await;
    // Rule 4.
    outcome.map(|(_, answered)| answered).map_err(|why| format!("the tool {name} could not be called: {why}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parameters_are_read() {
        assert!(serde_json::from_value::<Listing>(json!({ "template": "t", "index": 0 })).is_ok_and(|listing| listing.cursor.is_none()));
        assert!(serde_json::from_value::<Listing>(json!({ "template": "t", "index": 0, "cursor": "next" })).is_ok());
        assert!(serde_json::from_value::<Listing>(json!({ "index": 0 })).is_err());
        let calling: Calling = serde_json::from_value(json!({ "template": "t", "index": 0, "name": "memory_remember", "arguments": { "text": "hi" } })).expect("a call");
        assert_eq!(calling.arguments.expect("arguments")["text"], "hi");
        assert!(serde_json::from_value::<Calling>(json!({ "template": "t", "index": 0, "name": "memory_remember" })).is_ok());
        // Arguments are an object, as MCP has them.
        assert!(serde_json::from_value::<Calling>(json!({ "template": "t", "index": 0, "name": "n", "arguments": "text" })).is_err());
        assert!(serde_json::from_value::<Reading>(json!({ "template": "t", "index": 0, "uri": "memory://one" })).is_ok());
        assert!(serde_json::from_value::<Reading>(json!({ "template": "t", "index": 0 })).is_err());
    }

    #[test]
    fn a_page_is_mcps_own() {
        assert_eq!(page(None), Ok(None));
        assert_eq!(serde_json::to_value(page(Some("next".to_string())).expect("a page")).expect("JSON"), json!({ "cursor": "next" }));
    }

    #[test]
    fn a_call_and_its_response_are_said_under_one_id() {
        let arguments = json!({ "text": "hi" }).as_object().cloned();
        let call = serde_json::to_value(called("call-1", "memory_remember", arguments.as_ref())).expect("JSON");
        assert_eq!(call, json!({ "type": "assistant_tool_call", "id": "call-1", "name": "memory_remember", "arguments": "{\"text\":\"hi\"}" }));
        // A call with no arguments says none.
        assert!(serde_json::to_value(called("call-1", "n", None)).expect("JSON").get("arguments").is_none());
        let result: CallToolResult = serde_json::from_value(json!({ "content": [{ "type": "text", "text": "kept" }], "isError": false })).expect("a result");
        let response = serde_json::to_value(responded("call-1", "memory_remember", &Ok(result))).expect("JSON");
        assert_eq!((response["type"].clone(), response["id"].clone(), response["content"][0]["text"].clone()), (json!("tool_response"), json!("call-1"), json!("kept")));
        // A call that could not be made is said as a notification, and not as a response.
        let failed = serde_json::to_value(responded("call-1", "memory_remember", &Err("the stream ended".to_string()))).expect("JSON");
        assert_eq!((failed["type"].clone(), failed["is_fatal"].clone()), (json!("notification"), json!(false)));
        // Every chunk said is one a puppet takes.
        for chunk in [call, response, failed] {
            assert!(serde_json::from_value::<AgenticLoopChunk>(chunk).is_ok());
        }
        assert_ne!(call_id(), call_id());
    }

    /// The next command sent to the puppet, as JSON.
    async fn sent(commands: &mut tokio::sync::mpsc::UnboundedReceiver<Down>) -> Value {
        serde_json::to_value(commands.recv().await.expect("a command")).expect("JSON")
    }

    #[test]
    fn a_call_is_said_made_and_its_response_said_in_that_order() {
        tokio::runtime::Builder::new_current_thread().build().expect("a runtime").block_on(async {
            let (link, mut commands) = Link::new();
            let calling = || serde_json::from_value::<Calling>(json!({ "template": "t", "index": 0, "name": "memory_remember", "arguments": { "text": "hi" } })).expect("a call");
            // In no run, nothing is called, and nothing is sent.
            link.heard(&json!({ "type": "hello", "mode": "eager", "run": null }).to_string());
            assert!(call(&link, calling()).await.is_err_and(|why| why.contains("is in no run")));
            assert!(commands.try_recv().is_err());
            // In a run: the call is said, then made, then its response said.
            link.heard(&json!({ "type": "run", "id": "r", "request": { "type": "autonomous" } }).to_string());
            let puppet = async {
                let said = sent(&mut commands).await;
                assert_eq!((said["type"].clone(), said["run"].clone(), said["chunk"]["type"].clone(), said["chunk"]["name"].clone()), (json!("emit"), json!("r"), json!("assistant_tool_call"), json!("memory_remember")));
                link.heard(&json!({ "type": "answer", "id": said["id"], "ok": null }).to_string());
                let made = sent(&mut commands).await;
                assert_eq!((made["type"].clone(), made["params"]["name"].clone(), made["params"]["arguments"]["text"].clone()), (json!("call_tool"), json!("memory_remember"), json!("hi")));
                link.heard(&json!({ "type": "answer", "id": made["id"], "ok": { "content": [{ "type": "text", "text": "kept" }], "isError": false } }).to_string());
                let response = sent(&mut commands).await;
                assert_eq!((response["type"].clone(), response["chunk"]["type"].clone(), response["chunk"]["content"][0]["text"].clone()), (json!("emit"), json!("tool_response"), json!("kept")));
                // The call and its response carry one id.
                assert_eq!(response["chunk"]["id"], said["chunk"]["id"]);
                link.heard(&json!({ "type": "answer", "id": response["id"], "ok": null }).to_string());
            };
            let (answered, ()) = tokio::join!(call(&link, calling()), puppet);
            assert_eq!(answered.expect("the tool's result")["content"][0]["text"], "kept");
        });
    }
}
