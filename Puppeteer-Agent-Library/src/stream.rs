//! The stream to the Puppeteer tool: dialled, kept, and what is done
//! on it.
//!
//! The stream is a WebSocket on the tool's API, opened through the
//! civilization: a request to the tool's API that asks for the upgrade, and,
//! once the tool has answered `101`, the WebSocket spoken over that
//! request's body, both ways. What is said on it is the
//! [`protocol`](crate::protocol).
//!
//! # When it is held
//!
//! A scope a program holds open on the civilization keeps its container
//! running, so holding the stream is staying up:
//!
//! - **The eager puppet holds it always**, from its registration. Lost,
//!   it is dialled again.
//! - **The lazy puppet holds it only while a run is open.** It is
//!   dialled when a run begins, and ended when the run has ended and
//!   no MCP command is still in flight. Then nothing of the puppet's
//!   holds it up, and it stops as any lazy agent does.
//!
//! A dial that fails is tried again after [`FIRST`], and each time
//! after twice as long, up to [`LONGEST`]. One that is refused is not:
//! see [`Undialled::Refused`]. The open run ends with the refusal, since
//! nobody could ever end it, and the puppet asks again only when its next
//! run begins.
//!
//! # Where the puppet dies
//!
//! A puppet that was killed ends its program when the stream it was
//! killed on ends, with the status [`KILLED`]: see
//! [`protocol`](crate::protocol), rule 7. The program is the
//! container's own, so the container ends with it, and the civilization
//! takes that as it takes any container that exits on its own.

use std::time::Duration;

use diverge_sdk::civilization::endpoints::tools::api::client::execute::execute;
use diverge_sdk::civilization::endpoints::tools::api::client::request::Frame as Request;
use diverge_sdk::civilization::endpoints::tools::api::server::response::Frame as Answer;
use diverge_sdk::shared::containers::api::request::Head;
use diverge_sdk::shared::error::Error;
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, DuplexStream};
use tokio::task::JoinSet;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::client::generate_key;
use tokio_tungstenite::tungstenite::protocol::{Role, WebSocketConfig};

use crate::protocol::{Cause, Down, Mode, PATH, Up};
use crate::state::Shared;
use crate::mcp;

/// How long a failed dial waits before the next, at first.
const FIRST: Duration = Duration::from_secs(1);

/// The longest a failed dial waits before the next.
const LONGEST: Duration = Duration::from_secs(30);

/// How many bytes the pipe between the WebSocket and the request's
/// body holds.
const PIPE: usize = 64 * 1024;

/// How long the stream's end waits for the tool to close its side.
const CLOSING: Duration = Duration::from_secs(5);

/// The status a killed puppet's program ends with.
const KILLED: i32 = 1;

/// Why the stream is opened, as the request says it.
const OPENING: &str = "To open this puppet's stream to its Puppeteer.";

/// Why the tool was not reached.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Undialled {
    /// The puppet may not reach it: its authorizer or the tool said no.
    /// That is respected, and not asked again.
    Refused(String),
    /// It could not be reached now.
    Failed(String),
}

impl From<String> for Undialled {
    fn from(why: String) -> Self {
        Undialled::Failed(why)
    }
}

/// An error in the words of whoever gave it.
fn said(error: &Error) -> String {
    match error.0.as_str() {
        Some(text) => text.to_string(),
        None => error.0.to_string(),
    }
}

/// How the WebSocket is spoken, with no limit on a message: the
/// civilization's own, 64 MiB for each message a puppet is handed, is the
/// only one, and a hello states a whole run.
fn unlimited() -> WebSocketConfig {
    WebSocketConfig::default().max_message_size(None).max_frame_size(None)
}

/// Keep the stream, for the container's life: see the module.
pub async fn keep(state: Shared) {
    let mut open = state.runs.watch();
    let mut wait = FIRST;
    loop {
        // The lazy puppet dials only for a run.
        if state.mode == Mode::Lazy && open.wait_for(|open| *open).await.is_err() {
            return;
        }
        match dial(&state).await {
            Ok(socket) => {
                wait = FIRST;
                session(&state, socket).await;
                // Killed on that stream, which has ended: the answer
                // went before it did.
                if state.runs.dying() {
                    std::process::exit(KILLED);
                }
            }
            Err(Undialled::Refused(why)) => {
                eprintln!("{why}");
                state.runs.refused(&why).await;
                wait = FIRST;
                if open.wait_for(|open| *open).await.is_err() {
                    return;
                }
                continue;
            }
            Err(Undialled::Failed(why)) => eprintln!("the Puppeteer tool could not be reached: {why}"),
        }
        // A stream that is still wanted is dialled again, after a wait.
        if state.mode == Mode::Eager || *open.borrow() {
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(LONGEST);
        }
    }
}

/// Dial the tool: its API asked for the upgrade, and the WebSocket
/// over what answers. The rules:
///
/// 1. The request has no body and no length: the proxy upgrades only
///    a request with neither.
/// 2. Anything but a `101` is the dial's failure, and a refusal, the
///    authorizer's or the tool's `403`, is that.
/// 3. After it, what the WebSocket writes is the request's body, and
///    what the tool's answer carries is what the WebSocket reads.
/// 4. The WebSocket dropped ends the request and cancels it, so the
///    scope is not left open on the civilization.
async fn dial(state: &Shared) -> Result<WebSocketStream<DuplexStream>, Undialled> {
    let puppeteer = state.puppeteer.get().ok_or_else(|| "the puppet is not registered".to_string())?;
    // Rule 1.
    let headers = [("connection", "upgrade".to_string()), ("upgrade", "websocket".to_string()), ("sec-websocket-version", "13".to_string()), ("sec-websocket-key", generate_key())];
    let request = &Request { justification: Some(OPENING.to_string()), tool: puppeteer.clone(), head: Head { method: "GET".to_string(), path: PATH.to_string(), headers: headers.into_iter().map(|(name, value)| (name.to_string(), value)).collect() }, relay: None };
    let (mut answers, api) = state.civilization.open(&state.client, "the Puppeteer tool", |handle| async move { execute(&handle, request).await }).await?;
    // Rule 2.
    let refused = |message: Option<String>| {
        Err(Undialled::Refused(match message {
            Some(message) => format!("the puppet is not authorized to reach its Puppeteer tool: {message}"),
            None => "the puppet is not authorized to reach its Puppeteer tool".to_string(),
        }))
    };
    let failed = |why: String| Err(Undialled::Failed(why));
    match answers.next().await {
        Some(Ok(Answer::Head(head))) if head.status == 101 => {}
        Some(Ok(Answer::Head(head))) if head.status == 403 => return refused(Some("the tool does not know it as a puppet of its own".to_string())),
        Some(Ok(Answer::Head(head))) => return failed(format!("the tool answered {}", head.status)),
        Some(Ok(Answer::NotFound)) => return failed("the civilization finds no Puppeteer tool of this puppet's".to_string()),
        Some(Ok(Answer::Unauthorized)) => return refused(None),
        Some(Ok(Answer::UnauthorizedWithMessage(message))) => return refused(Some(message)),
        Some(Ok(Answer::UnauthorizedWithError(error))) => return failed(format!("its authorizer could not decide: {}", said(&error))),
        Some(Ok(Answer::NoApi)) => return failed("the tool's image declares no API".to_string()),
        Some(Ok(Answer::Error(error))) => return failed(said(&error)),
        Some(Ok(Answer::Body(_))) => return failed("the tool answered a body before a head".to_string()),
        Some(Err(error)) => return failed(error.to_string()),
        None => return failed("the tool did not answer".to_string()),
    }
    // Rule 3.
    let (ours, theirs) = tokio::io::duplex(PIPE);
    let (mut from_socket, mut to_socket) = tokio::io::split(theirs);
    tokio::spawn(async move {
        let mut bytes = vec![0; PIPE];
        while let Ok(count @ 1..) = from_socket.read(&mut bytes).await {
            if api.body(&bytes[..count]).await.is_err() {
                break;
            }
        }
        // Rule 4.
        let _ = api.end().await;
        let _ = api.cancel().await;
    });
    tokio::spawn(async move {
        while let Some(Ok(Answer::Body(bytes))) = answers.next().await {
            if to_socket.write_all(&bytes).await.is_err() {
                break;
            }
        }
        let _ = to_socket.shutdown().await;
    });
    Ok(WebSocketStream::from_raw_socket(ours, Role::Client, Some(unlimited())).await)
}

/// One stream, from its hello to its end. The rules:
///
/// 1. **Everything the puppet says goes out in one order**: the hello,
///    what happens to the run, and every answer.
/// 2. **A command is answered once.** `emit`, `end` and `autonomous`
///    are done here, one after another, in the order they arrive. An
///    MCP command is a task of its own, answered when it is done, and
///    `autonomous` is answered when a run begins.
/// 3. **The lazy puppet ends the stream** when no run is open, no MCP
///    command is in flight and nothing waits to be said. One that was
///    killed does not: the tool ends that stream, once it has the
///    answer.
/// 4. **The stream's end leaves the run as it is.** The next stream's
///    hello states it. An MCP command still in flight is dropped
///    unanswered: whoever sent it sees the stream end.
/// 5. **A killed puppet's stream ends without the closing**: there is
///    no next stream, and the program ends as soon as this returns.
pub(crate) async fn session<S: AsyncRead + AsyncWrite + Unpin>(state: &Shared, mut socket: WebSocketStream<S>) {
    let (up, mut said) = state.runs.attach(state.mode).await;
    let mut open = state.runs.watch();
    let mut commands = JoinSet::new();
    loop {
        // Rule 3.
        if state.mode == Mode::Lazy && !state.runs.dying() && !*open.borrow_and_update() && commands.is_empty() && said.is_empty() {
            break;
        }
        tokio::select! {
            biased;
            // Rule 1.
            Some(saying) = said.recv() => {
                let Ok(text) = serde_json::to_string(&saying) else { continue };
                if socket.send(Message::text(text)).await.is_err() {
                    break;
                }
            }
            Some(done) = commands.join_next() => {
                if let Ok(answer) = done {
                    let _ = up.send(answer);
                }
            }
            heard = socket.next() => match heard {
                // Rule 2.
                Some(Ok(Message::Text(text))) => {
                    if let Some(answer) = command(state, text.as_str(), &mut commands).await {
                        let _ = up.send(answer);
                    }
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                // A ping is answered by the WebSocket itself.
                Some(Ok(_)) => {}
            },
            changed = open.changed() => {
                if changed.is_err() {
                    break;
                }
            }
        }
    }
    // Rule 4.
    state.runs.detach().await;
    // Rule 5.
    if state.runs.dying() {
        return;
    }
    let _ = socket.close(None).await;
    let _ = tokio::time::timeout(CLOSING, async { while let Some(Ok(_)) = socket.next().await {} }).await;
}

/// One command, read and done: its answer, or `None` for a command
/// answered later: an MCP command, whose answer comes from its task,
/// and `autonomous`, whose answer comes when a run begins. The rules:
///
/// 1. Text that is no JSON object with an `id` cannot be answered, and
///    is not.
/// 2. A command that cannot be read is answered with why. A chunk
///    that is not a chunk is such a command: it is never said.
/// 3. The lazy puppet refuses `autonomous`.
/// 4. The eager puppet asks the proxy for a run of its own, and the
///    command is answered when a run begins, and not before: see
///    [`runs`](crate::runs). It waits for as long as that takes. One
///    that arrives while a run is open, and one the proxy refuses, are
///    answered at once, with why.
/// 5. `kill` is answered at once: with why not, or `ok`, from which
///    the puppet is dying: see [`runs`](crate::runs). A dying puppet
///    does no command, and answers each with that.
async fn command(state: &Shared, text: &str, commands: &mut JoinSet<Up>) -> Option<Up> {
    // Rule 1.
    let value: Value = serde_json::from_str(text).ok()?;
    let id = value.get("id")?.as_str()?.to_string();
    // Rule 2.
    let down = match serde_json::from_value(value) {
        Ok(down) => down,
        Err(error) => return Some(Up::answer(id, Err(format!("not a command: {error}")))),
    };
    let done = |outcome: Result<(), String>| outcome.map(|()| Value::Null);
    // Rule 5.
    if state.runs.dying() {
        return Some(Up::answer(id, Err("the puppet was killed, and does nothing more".to_string())));
    }
    match down {
        // Rule 5.
        Down::Kill { notification, .. } => Some(Up::answer(id, done(state.runs.kill(notification).await))),
        Down::Emit { run, chunk, .. } => Some(Up::answer(id, done(state.runs.emit(&run, *chunk).await))),
        Down::End { run, .. } => Some(Up::answer(id, done(if state.runs.end(&run, Cause::End).await { Ok(()) } else { Err(format!("no run {run} is open")) }))),
        // Rule 3.
        Down::Autonomous { .. } if state.mode == Mode::Lazy => Some(Up::answer(id, Err("a lazy puppet begins no run of its own".to_string()))),
        // Rule 4.
        Down::Autonomous { .. } => {
            if let Err(why) = state.runs.await_own(&id).await {
                return Some(Up::answer(id, Err(why)));
            }
            match state.client.autonomous().await {
                Ok(()) => None,
                Err(error) => {
                    state.runs.forget_own(&id).await;
                    Some(Up::answer(id, Err(format!("the puppet could not ask for a run of its own: {error}"))))
                }
            }
        }
        Down::ListTools { params, .. } => {
            let state = state.clone();
            commands.spawn(async move { Up::answer(id, mcp::list_tools(&state.client, params).await) });
            None
        }
        Down::CallTool { params, .. } => {
            let state = state.clone();
            commands.spawn(async move { Up::answer(id, mcp::call_tool(&state.client, params).await) });
            None
        }
        Down::ListResources { params, .. } => {
            let state = state.clone();
            commands.spawn(async move { Up::answer(id, mcp::list_resources(&state.client, params).await) });
            None
        }
        Down::ReadResource { params, .. } => {
            let state = state.clone();
            commands.spawn(async move { Up::answer(id, mcp::read_resource(&state.client, params).await) });
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use diverge_sdk::container_proxy::inside::agent::run::request::Request as Handed;
    use serde_json::json;

    use super::*;
    use crate::state::State;

    /// The next thing the puppet says, as the tool reads it.
    async fn heard(tool: &mut WebSocketStream<DuplexStream>) -> Value {
        match tokio::time::timeout(CLOSING, tool.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => serde_json::from_str(text.as_str()).expect("JSON"),
            other => panic!("the puppet said {other:?}"),
        }
    }

    /// The tool says `command`.
    async fn say(tool: &mut WebSocketStream<DuplexStream>, command: Value) {
        tool.send(Message::text(command.to_string())).await.expect("sent");
    }

    #[test]
    fn a_run_is_told_emitted_into_and_ended() {
        tokio::runtime::Builder::new_current_thread().enable_time().build().expect("a runtime").block_on(async {
            let state = Arc::new(State::new(Mode::Lazy));
            // A run begins before any stream: the hello states it.
            let (id, mut chunks) = state.runs.begin(Handed::Autonomous).await.expect("a run");
            let (ours, theirs) = tokio::io::duplex(PIPE);
            let mut tool = WebSocketStream::from_raw_socket(theirs, Role::Server, None).await;
            let puppet = {
                let state = state.clone();
                tokio::spawn(async move { session(&state, WebSocketStream::from_raw_socket(ours, Role::Client, None).await).await })
            };
            assert_eq!(heard(&mut tool).await, json!({ "type": "hello", "mode": "lazy", "run": { "id": id, "request": { "type": "autonomous" }, "enqueued": [] } }));
            // A chunk emitted is said in the run, and answered.
            say(&mut tool, json!({ "type": "emit", "id": "1", "run": id, "chunk": { "type": "assistant_text_content", "text": "hello" } })).await;
            assert_eq!(heard(&mut tool).await, json!({ "type": "answer", "id": "1", "ok": null }));
            assert_eq!(serde_json::to_value(chunks.recv().await.expect("a chunk")).expect("JSON")["text"], "hello");
            // What is not a chunk is refused, and not said.
            say(&mut tool, json!({ "type": "emit", "id": "2", "run": id, "chunk": { "type": "nothing" } })).await;
            assert!(heard(&mut tool).await["error"].is_string());
            // A lazy puppet begins no run of its own; a run that is not open is not ended.
            say(&mut tool, json!({ "type": "autonomous", "id": "3" })).await;
            assert!(heard(&mut tool).await["error"].is_string());
            say(&mut tool, json!({ "type": "end", "id": "4", "run": "other" })).await;
            assert!(heard(&mut tool).await["error"].is_string());
            // The end: the run's stream ends, the tool is told, and the command is answered.
            say(&mut tool, json!({ "type": "end", "id": "5", "run": id })).await;
            assert_eq!(heard(&mut tool).await, json!({ "type": "ended", "run": id, "cause": "end" }));
            assert_eq!(heard(&mut tool).await, json!({ "type": "answer", "id": "5", "ok": null }));
            assert!(chunks.recv().await.is_none());
            // With no run open, the lazy puppet ends the stream.
            assert!(matches!(tokio::time::timeout(CLOSING, tool.next()).await, Ok(Some(Ok(Message::Close(_))))));
            drop(tool);
            tokio::time::timeout(CLOSING, puppet).await.expect("the stream ended").expect("no panic");
        });
    }

    #[test]
    fn a_killed_puppet_says_why_and_keeps_the_stream_for_the_tool_to_end() {
        tokio::runtime::Builder::new_current_thread().enable_time().build().expect("a runtime").block_on(async {
            let state = Arc::new(State::new(Mode::Lazy));
            let (id, mut chunks) = state.runs.begin(Handed::Autonomous).await.expect("a run");
            let (ours, theirs) = tokio::io::duplex(PIPE);
            let mut tool = WebSocketStream::from_raw_socket(theirs, Role::Server, None).await;
            let puppet = {
                let state = state.clone();
                tokio::spawn(async move { session(&state, WebSocketStream::from_raw_socket(ours, Role::Client, None).await).await })
            };
            assert_eq!(heard(&mut tool).await["type"], "hello");
            // In a run, with no notification: refused, and the puppet lives.
            say(&mut tool, json!({ "type": "kill", "id": "1" })).await;
            assert!(heard(&mut tool).await["error"].is_string());
            assert!(!state.runs.dying());
            // With one: it is the run's last word, and the puppet is dying.
            say(&mut tool, json!({ "type": "kill", "id": "2", "notification": "done" })).await;
            assert_eq!(heard(&mut tool).await, json!({ "type": "answer", "id": "2", "ok": null }));
            assert!(state.runs.dying());
            let last = serde_json::to_value(chunks.recv().await.expect("a chunk")).expect("JSON");
            assert_eq!((&last["is_fatal"], &last["message"]), (&json!(true), &json!("done")));
            // Dying, it does nothing more, and says nothing more in the run.
            say(&mut tool, json!({ "type": "emit", "id": "3", "run": id, "chunk": { "type": "assistant_text_content", "text": "more" } })).await;
            assert!(heard(&mut tool).await["error"].is_string());
            say(&mut tool, json!({ "type": "end", "id": "4", "run": id })).await;
            assert!(heard(&mut tool).await["error"].is_string());
            assert!(chunks.try_recv().is_err());
            // The stream is the tool's to end: the puppet's session ends with it.
            assert!(!puppet.is_finished());
            tool.close(None).await.expect("closed");
            tokio::time::timeout(CLOSING, puppet).await.expect("the stream ended").expect("no panic");
        });
    }
}
