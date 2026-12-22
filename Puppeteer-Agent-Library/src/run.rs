//! `POST /run` and `POST /enqueue`: the two calls a run is made of.
//!
//! The proxy starts every run. It posts `/run` when the puppet is
//! handed something and no run is in progress, and `/enqueue` with
//! whatever arrives while one is. The puppet does nothing with either
//! but keep it and tell the tool: see [`runs`](crate::runs).

use std::convert::Infallible;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::sse::{Event, Sse};
use diverge_sdk::container_proxy::inside::agent::enqueue;
use diverge_sdk::container_proxy::inside::agent::run::request::Request;
use diverge_sdk::provider::endpoints::containers::agents::run::server::response::AgenticLoopChunk;
use futures_util::Stream;
use serde_json::{Value, json};

use crate::protocol::Cause;
use crate::register;
use crate::runs::Refused;
use crate::state::Shared;

/// A refusal: a status, and `{"kind":…,"error":…}`.
type Refusal = (StatusCode, Json<Value>);

/// A refusal.
fn refused(status: StatusCode, kind: &str, error: &str) -> Refusal {
    (status, Json(json!({ "kind": kind, "error": error })))
}

/// Ends its run as dropped when it is dropped: the stream `/run`
/// answered with holds one, so the proxy letting go of the stream is
/// the run's end. A run the tool ended first is no longer open, and
/// then this does nothing. `Drop` cannot wait, so it is a task of its
/// own.
struct LetGo {
    state: Shared,
    id: String,
}

impl Drop for LetGo {
    fn drop(&mut self) {
        let (state, id) = (self.state.clone(), std::mem::take(&mut self.id));
        tokio::spawn(async move { state.runs.end(&id, Cause::Dropped).await });
    }
}

/// `POST /run`: one run, of any kind: a chat's messages, a structured
/// decision, or nothing for a run of the puppet's own. The rules:
///
/// 1. A run before the registration is `409 {"kind":"unregistered"}`.
/// 2. One run at a time: a run while another is open is
///    `409 {"kind":"busy"}`. A puppet that was killed begins none:
///    `409 {"kind":"dying"}`.
/// 3. Otherwise `200`, as server-sent events: every `data:` one chunk
///    of the run, as JSON. Whatever was handed is taken as it is, and
///    told to the tool.
/// 4. The stream carries the chunks the tool has the puppet say, and
///    no other: not even what was handed is said back. It ends when
///    the tool ends the run.
pub async fn run(State(state): State<Shared>, Json(request): Json<Request>) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, Refusal> {
    // Rule 1.
    if register::puppeteer().is_none() {
        return Err(refused(StatusCode::CONFLICT, "unregistered", "no agent has been registered"));
    }
    // Rule 2.
    let (id, chunks) = match state.runs.begin(request).await {
        Ok(begun) => begun,
        Err(Refused::Busy) => return Err(refused(StatusCode::CONFLICT, "busy", "a run is in progress")),
        Err(Refused::Dying) => return Err(refused(StatusCode::CONFLICT, "dying", "the agent was killed, and is ending")),
    };
    // Rules 3 and 4.
    let held = LetGo { state, id };
    Ok(Sse::new(futures_util::stream::unfold((chunks, held), |(mut chunks, held)| async move { chunks.recv().await.map(|chunk| (Ok(event(&chunk)), (chunks, held))) })))
}

/// `POST /enqueue`: messages for the run in progress, or a structured
/// decision for the decision's run in progress, answered at once. The
/// rules:
///
/// 1. `204` is everything accepted: it has joined the open run, and
///    the tool is told.
/// 2. No run open, or a decision for a run no decision started, is
///    `409 {"kind":"closed"}`, nothing accepted: the proxy keeps it,
///    and starts the next run on it.
pub async fn enqueue(State(state): State<Shared>, Json(request): Json<enqueue::request::Request>) -> Result<StatusCode, Refusal> {
    let joined = match request {
        enqueue::request::Request::Chat { messages } => state.runs.enqueue(messages).await,
        enqueue::request::Request::StructuredDecisions(decision) => state.runs.decide(decision).await,
    };
    match joined {
        // Rule 1.
        Ok(()) => Ok(StatusCode::NO_CONTENT),
        // Rule 2.
        Err(_) => Err(refused(StatusCode::CONFLICT, "closed", "no run is open")),
    }
}

/// One chunk, as the event that carries it: its JSON as the data.
fn event(chunk: &AgenticLoopChunk) -> Event {
    Event::default().data(serde_json::to_string(chunk).unwrap_or_else(|error| json!({ "type": "notification", "is_fatal": true, "message": { "kind": "chunk", "error": error.to_string() } }).to_string()))
}
