//! The protocol a puppet and the Puppeteer tool speak.
//!
//! The puppet opens a WebSocket on the tool's API, at [`PATH`]. Every
//! message is text: one JSON object with a `type`. What the puppet
//! says is an [`Up`]; what the tool says is a [`Down`]. The tool knows
//! which puppet it is from the caller the civilization stamps on the
//! request, so nothing here says who is speaking.
//!
//! The rules:
//!
//! 1. **[`Up::Hello`] is first**, on every connection, and states the
//!    open run in full. So a connection lost and made again loses
//!    nothing: a message is known by its `key`, and a run by its id.
//! 2. **Every [`Down`] is a command**, with an `id` the tool chooses,
//!    and gets exactly one [`Up::Answer`] with that id.
//! 3. **`emit`, `end` and `autonomous` are done in the order they
//!    arrive.** An MCP command runs beside whatever else is running,
//!    and is answered when it is done: answers come in any order.
//! 4. **`autonomous` is answered when a run begins**, however long
//!    that takes, and with no time limit: `ok`, with the run's id as
//!    `run`, where the run that begins is the puppet's own; an error
//!    where another run begins instead, where a run is open already,
//!    or where the run could not be asked for. The run of its own is
//!    told by a `run` before the answer.
//! 5. **The puppet says nothing of its own.** A run's stream carries
//!    the chunks of the `emit` commands and no other, and ends at an
//!    `end` command and not before.
//! 6. **MCP's own shapes pass through unchanged**: a command's
//!    `params` are the MCP request's, and its answer's `ok` is the MCP
//!    result.
//! 7. **`kill` ends the puppet's program**, and with it its container.
//!    In a run it carries a `notification`, which the puppet says in
//!    that run as a fatal notification, the run's last word; in no run
//!    it carries none. One without a notification in a run, and one
//!    with a notification in no run, are answered with an error, and
//!    the puppet lives. Otherwise the answer is `ok`, and from then
//!    the puppet does no other command and begins no run. It ends its
//!    program when the stream ends, and not before: the tool ends the
//!    stream once it has the answer, so the answer is never lost to
//!    the death it announces.

use diverge_sdk::container_proxy::inside::agent::run::request::{Message, Request};
use diverge_sdk::provider::endpoints::containers::agents::run::server::response::AgenticLoopChunk;
use diverge_sdk::shared::containers::structured_decisions::Decision;
use rmcp::model::{CallToolRequestParams, PaginatedRequestParams, ReadResourceRequestParams};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The path, on the tool's API, the puppet opens its WebSocket at.
pub const PATH: &str = "/api/puppet";

/// Which of the two puppets: how its image says it is kept running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Kept running for as long as it is. It holds its stream always,
    /// and begins a run of its own when it is told to.
    Eager,
    /// Run while something holds it. It holds its stream only while a
    /// run is open, and begins no run of its own.
    Lazy,
}

/// A run in progress, in full: what [`Up::Hello`] states.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Open {
    /// The run's id, which every command about it names.
    pub id: String,
    /// What `/run` was handed, as it was: a chat's messages, a
    /// structured decision, or nothing for a run of the puppet's own.
    pub request: Request,
    /// Every message that joined the run after it began, in order.
    pub enqueued: Vec<Message>,
    /// Every structured decision that joined the run after it began,
    /// in order: a run a decision started takes more.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<Decision>,
}

/// Why a run is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    /// The tool ended it, with an `end` command.
    End,
    /// The proxy let go of it: whoever the run was for is gone.
    Dropped,
}

/// How a command went.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// It was done. `null` for a command that answers nothing; an MCP
    /// command's result, as MCP shapes it.
    Ok(Value),
    /// It was not, and why.
    Error(String),
}

/// What the puppet says to the tool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Up {
    /// First on every connection: which puppet this is, and the run
    /// in progress, or `null`.
    Hello {
        /// Eager or lazy.
        mode: Mode,
        /// The open run in full.
        run: Option<Open>,
    },
    /// A run began.
    Run {
        /// Its id.
        id: String,
        /// What `/run` was handed.
        request: Request,
    },
    /// Messages joined the open run.
    Enqueued {
        /// The run they joined.
        run: String,
        /// The messages, in order.
        messages: Vec<Message>,
    },
    /// A structured decision joined the open run, one a decision
    /// started.
    Decided {
        /// The run it joined.
        run: String,
        /// The decision.
        decision: Decision,
    },
    /// The run is over.
    Ended {
        /// The run.
        run: String,
        /// Why.
        cause: Cause,
    },
    /// The one answer to a command: `{"ok":…}` or `{"error":"…"}`
    /// beside the command's `id`.
    Answer {
        /// The command's id.
        id: String,
        /// How it went.
        #[serde(flatten)]
        outcome: Outcome,
    },
}

/// What the tool says to the puppet: a command.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Down {
    /// Say this chunk in that run. A chunk that is not one is refused
    /// and not said: the provider stops the whole container on a chunk
    /// it cannot read.
    Emit {
        /// The command's id.
        id: String,
        /// The run to say it in.
        run: String,
        /// The chunk, as a run's stream carries one.
        chunk: Box<AgenticLoopChunk>,
    },
    /// End that run.
    End {
        /// The command's id.
        id: String,
        /// The run to end.
        run: String,
    },
    /// Begin a run of the puppet's own. The eager puppet asks the
    /// proxy for one, and answers when a run begins; the lazy puppet
    /// refuses.
    Autonomous {
        /// The command's id.
        id: String,
    },
    /// End the puppet's program: rule 7.
    Kill {
        /// The command's id.
        id: String,
        /// What the fatal notification says, any JSON: present in a
        /// run, absent in none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        notification: Option<Value>,
    },
    /// MCP `tools/list`, as the puppet.
    ListTools {
        /// The command's id.
        id: String,
        /// The page asked for. Absent, the first.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        params: Option<PaginatedRequestParams>,
    },
    /// MCP `tools/call`, as the puppet.
    CallTool {
        /// The command's id.
        id: String,
        /// The tool, by the name the puppet is served it under, and
        /// its arguments.
        params: CallToolRequestParams,
    },
    /// MCP `resources/list`, as the puppet.
    ListResources {
        /// The command's id.
        id: String,
        /// The page asked for. Absent, the first.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        params: Option<PaginatedRequestParams>,
    },
    /// MCP `resources/read`, as the puppet.
    ReadResource {
        /// The command's id.
        id: String,
        /// The resource, by its URI.
        params: ReadResourceRequestParams,
    },
}

impl Up {
    /// The answer to the command `id`: done, with what it answers, or
    /// not, with why.
    pub fn answer(id: String, outcome: Result<Value, String>) -> Self {
        Up::Answer { id, outcome: outcome.map_or_else(Outcome::Error, Outcome::Ok) }
    }
}

#[cfg(test)]
mod tests {
    use rmcp::model::ContentBlock;
    use serde_json::json;

    use super::*;

    /// What the puppet says, as the tool reads it.
    #[test]
    fn what_the_puppet_says() {
        let message = Message { key: "k".to_string(), content: vec![ContentBlock::text("hi")] };
        let request = Request::Chat { messages: vec![message.clone()] };
        for (said, expected) in [
            (Up::Hello { mode: Mode::Lazy, run: None }, json!({ "type": "hello", "mode": "lazy", "run": null })),
            (Up::Run { id: "r".to_string(), request: Request::Autonomous }, json!({ "type": "run", "id": "r", "request": { "type": "autonomous" } })),
            (Up::Ended { run: "r".to_string(), cause: Cause::Dropped }, json!({ "type": "ended", "run": "r", "cause": "dropped" })),
            (Up::answer("c".to_string(), Ok(Value::Null)), json!({ "type": "answer", "id": "c", "ok": null })),
            (Up::answer("c".to_string(), Err("no".to_string())), json!({ "type": "answer", "id": "c", "error": "no" })),
        ] {
            assert_eq!(serde_json::to_value(&said).expect("JSON"), expected);
            assert_eq!(serde_json::from_value::<Up>(expected).expect("read back"), said);
        }
        // A run in full, and messages that joined it.
        let hello = serde_json::to_value(Up::Hello { mode: Mode::Eager, run: Some(Open { id: "r".to_string(), request, enqueued: vec![message.clone()], decisions: Vec::new() }) }).expect("JSON");
        // No decisions joined, none are written.
        assert!(hello["run"].get("decisions").is_none());
        assert_eq!(hello["run"]["request"]["type"], "chat");
        assert_eq!(hello["run"]["request"]["messages"][0]["key"], "k");
        assert_eq!(hello["run"]["enqueued"][0]["key"], "k");
        let enqueued = serde_json::to_value(Up::Enqueued { run: "r".to_string(), messages: vec![message] }).expect("JSON");
        assert_eq!(enqueued["type"], "enqueued");
        assert_eq!(enqueued["messages"][0]["content"][0]["text"], "hi");
        // A decision that joined.
        let decision: Decision = serde_json::from_value(json!({ "key": "d2", "content": [], "questions": [{ "type": "noul", "id": "q", "instructions": [] }] })).expect("a decision");
        let decided = serde_json::to_value(Up::Decided { run: "r".to_string(), decision }).expect("JSON");
        assert_eq!((decided["type"].clone(), decided["run"].clone(), decided["decision"]["key"].clone()), (json!("decided"), json!("r"), json!("d2")));
        assert!(matches!(serde_json::from_value::<Up>(decided), Ok(Up::Decided { .. })));
    }

    /// What the tool says, as the puppet reads it.
    #[test]
    fn what_the_tool_says() {
        let chunk = json!({ "type": "assistant_text_content", "text": "hello" });
        assert!(matches!(serde_json::from_value(json!({ "type": "emit", "id": "1", "run": "r", "chunk": chunk })), Ok(Down::Emit { .. })));
        assert!(serde_json::from_value::<Down>(json!({ "type": "emit", "id": "1", "run": "r", "chunk": { "type": "nothing" } })).is_err());
        assert_eq!(serde_json::from_value::<Down>(json!({ "type": "end", "id": "2", "run": "r" })).expect("end"), Down::End { id: "2".to_string(), run: "r".to_string() });
        assert_eq!(serde_json::from_value::<Down>(json!({ "type": "autonomous", "id": "3" })).expect("autonomous"), Down::Autonomous { id: "3".to_string() });
        assert_eq!(serde_json::from_value::<Down>(json!({ "type": "kill", "id": "8" })).expect("kill"), Down::Kill { id: "8".to_string(), notification: None });
        assert_eq!(serde_json::from_value::<Down>(json!({ "type": "kill", "id": "9", "notification": { "why": "done" } })).expect("kill"), Down::Kill { id: "9".to_string(), notification: Some(json!({ "why": "done" })) });
        assert!(matches!(serde_json::from_value(json!({ "type": "list_tools", "id": "4" })), Ok(Down::ListTools { params: None, .. })));
        assert!(matches!(serde_json::from_value(json!({ "type": "call_tool", "id": "5", "params": { "name": "memory_remember", "arguments": { "text": "hi" } } })), Ok(Down::CallTool { .. })));
        assert!(matches!(serde_json::from_value(json!({ "type": "list_resources", "id": "6" })), Ok(Down::ListResources { params: None, .. })));
        assert!(matches!(serde_json::from_value(json!({ "type": "read_resource", "id": "7", "params": { "uri": "memory://one" } })), Ok(Down::ReadResource { .. })));
    }
}
