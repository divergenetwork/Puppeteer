//! The streams the puppets open to this tool, and what is asked of a
//! puppet over one.
//!
//! A puppet opens a WebSocket on this tool's API, at
//! [`PATH`](puppeteer_agent_library::protocol::PATH), and the two
//! speak the [`protocol`](puppeteer_agent_library::protocol). A
//! [`Link`] is one such stream, as this tool holds it.
//!
//! The rules:
//!
//! 1. **Only a puppet this tool made opens one.** The daemon states
//!    who is calling, in a header no caller writes: an agent, by its
//!    template and its number. One this tool keeps no puppet by is
//!    refused.
//! 2. **A puppet has one stream.** One that opens another has lost
//!    the first: the new one takes its place.
//! 3. **The puppet says which run it is in, and what it was handed
//!    for it**: its hello states the open run, and it says when one
//!    begins and when one ends. So this tool knows what kind of run it
//!    is, a chat, a structured decision or a run of the puppet's own,
//!    and a decision's questions. The messages that join a run are
//!    not kept yet.
//! 4. **A command is answered once, or the stream ended.** Each is
//!    sent with an id of its own and waits for the answer with that
//!    id, so any number are in flight at once. A stream that ends
//!    answers none of them: each fails, saying so.
//! 5. **This tool ends a stream only of a puppet it killed.** The
//!    puppet has answered that it is dying, and ends its program when
//!    its stream ends: see the protocol's rule 7. Every other stream
//!    is the puppet's to end.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse as _, Response};
use diverge_sdk::container_proxy::inside::agent::run::request::Request;
use puppeteer_agent_library::protocol::{Down, Outcome, PATH, Up};
use serde_json::Value;
use tokio::sync::{Notify, mpsc, oneshot};

use crate::caller;
use crate::state::Shared;

/// A puppet, as a stream is its: its template, by id, and its number
/// among the agents of that template.
pub type Key = (String, u64);

/// One puppet's stream.
pub struct Link {
    /// The way to the puppet: what is sent down the stream.
    down: mpsc::UnboundedSender<Down>,
    /// The next command's id.
    next: AtomicU64,
    inner: Mutex<Inner>,
    /// Told once, when this tool ends the stream: rule 5.
    closing: Notify,
}

/// The run a puppet is in: rule 3.
#[derive(Debug, Clone, PartialEq)]
pub struct Running {
    /// Its id, which every command about it names.
    pub id: String,
    /// What the puppet was handed for it: a chat's messages, a
    /// structured decision, or nothing for a run of its own.
    pub request: Request,
    /// Whether the decision it was handed has been answered.
    pub answered: bool,
}

impl Running {
    /// The kind of run it is, in a word.
    pub fn kind(&self) -> &'static str {
        match self.request {
            Request::Chat { .. } => "chat",
            Request::StructuredDecisions(_) => "structured_decisions",
            Request::Autonomous => "autonomous",
        }
    }
}

/// What a link's lock protects.
#[derive(Default)]
struct Inner {
    /// The run the puppet is in: rule 3.
    run: Option<Running>,
    /// The commands in flight, each by its id: rule 4.
    waiting: HashMap<String, oneshot::Sender<Outcome>>,
    /// Whether the stream has ended.
    ended: bool,
}

impl Link {
    /// A link, and what is to be sent down its stream.
    pub(crate) fn new() -> (Arc<Self>, mpsc::UnboundedReceiver<Down>) {
        let (down, sent) = mpsc::unbounded_channel();
        (Arc::new(Link { down, next: AtomicU64::new(0), inner: Mutex::default(), closing: Notify::new() }), sent)
    }

    /// What the lock protects. A lock a panic left is taken all the
    /// same: nothing here is left half done.
    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The run the puppet is in, by its id: rule 3.
    pub fn run(&self) -> Option<String> {
        self.inner().run.as_ref().map(|running| running.id.clone())
    }

    /// The run the puppet is in, with what it was handed for it: rule
    /// 3.
    pub fn running(&self) -> Option<Running> {
        self.inner().run.clone()
    }

    /// The decision of the run `id` has been answered.
    pub fn answered(&self, id: &str) {
        if let Some(running) = self.inner().run.as_mut().filter(|running| running.id == id) {
            running.answered = true;
        }
    }

    /// One thing the puppet said: rule 3, and an answer handed to
    /// whoever waits for it. Text that is not the protocol's is not
    /// heard.
    pub(crate) fn heard(&self, text: &str) {
        let Ok(said) = serde_json::from_str::<Up>(text) else {
            return;
        };
        let mut inner = self.inner();
        match said {
            // A hello of the run already known leaves what is known of it.
            Up::Hello { run, .. } => {
                let answered = |id: &str| inner.run.as_ref().is_some_and(|running| running.id == id && running.answered);
                inner.run = run.map(|open| Running { answered: answered(&open.id), id: open.id, request: open.request });
            }
            Up::Run { id, request } => inner.run = Some(Running { id, request, answered: false }),
            Up::Ended { run, .. } => {
                if inner.run.as_ref().is_some_and(|running| running.id == run) {
                    inner.run = None;
                }
            }
            Up::Answer { id, outcome } => {
                if let Some(waiting) = inner.waiting.remove(&id) {
                    let _ = waiting.send(outcome);
                }
            }
            // What a puppet is handed is not kept yet.
            Up::Enqueued { .. } => {}
        }
    }

    /// The stream has ended: nothing waits on it any more. Rule 4.
    fn end(&self) {
        let mut inner = self.inner();
        inner.ended = true;
        inner.run = None;
        inner.waiting.clear();
    }

    /// End the stream: rule 5. Nothing is asked on it from now, and
    /// whoever serves it closes it.
    pub fn close(&self) {
        self.end();
        self.closing.notify_one();
    }

    /// Wait until this tool ends the stream: rule 5.
    pub(crate) async fn closed(&self) {
        self.closing.notified().await;
    }

    /// Send the puppet the command `made` of an id, and wait for its
    /// answer: what it answers, or why it was not done. Rule 4.
    pub async fn command(&self, made: impl FnOnce(String) -> Down) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed).to_string();
        let (answer, answered) = oneshot::channel();
        {
            let mut inner = self.inner();
            if inner.ended {
                return Err(ENDED.to_string());
            }
            inner.waiting.insert(id.clone(), answer);
        }
        if self.down.send(made(id.clone())).is_err() {
            self.inner().waiting.remove(&id);
            return Err(ENDED.to_string());
        }
        match answered.await {
            Ok(Outcome::Ok(value)) => Ok(value),
            Ok(Outcome::Error(why)) => Err(why),
            Err(_) => Err(ENDED.to_string()),
        }
    }
}

/// What a command that was not answered says: rule 4.
pub(crate) const ENDED: &str = "the stream to the puppet ended before it answered";

/// Every stream open now, each by its puppet.
#[derive(Default)]
pub struct Links(Mutex<HashMap<Key, Arc<Link>>>);

impl Links {
    /// The streams. A lock a panic left is taken all the same.
    fn held(&self) -> std::sync::MutexGuard<'_, HashMap<Key, Arc<Link>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The stream of the puppet `key`, where it has one open.
    pub fn of(&self, key: &Key) -> Option<Arc<Link>> {
        self.held().get(key).cloned()
    }

    /// The puppet `key` opened `link`: rule 2.
    fn attach(&self, key: Key, link: Arc<Link>) {
        if let Some(lost) = self.held().insert(key, link) {
            lost.end();
        }
    }

    /// The stream `link` of the puppet `key` has ended. One that has
    /// been replaced already leaves the newer where it is.
    fn detach(&self, key: &Key, link: &Arc<Link>) {
        link.end();
        let mut held = self.held();
        if held.get(key).is_some_and(|current| Arc::ptr_eq(current, link)) {
            held.remove(key);
        }
    }
}

/// The API a puppet opens its stream on.
pub fn routes(state: Shared) -> axum::Router {
    axum::Router::new().route(PATH, axum::routing::get(open)).with_state(state)
}

/// `GET /api/puppet`: a puppet's stream. Rule 1: `403` for a caller
/// that is no puppet of this tool's; otherwise the upgrade, and the
/// stream for as long as both ends keep it.
async fn open(State(state): State<Shared>, headers: HeaderMap, upgrade: WebSocketUpgrade) -> Response {
    let key = match caller::puppet(&headers) {
        Ok(key) => key,
        Err(why) => return (StatusCode::FORBIDDEN, why).into_response(),
    };
    match state.store.made(&state.client, &key.0, key.1).await {
        Ok(true) => {}
        Ok(false) => return (StatusCode::FORBIDDEN, "this tool made no such puppet").into_response(),
        Err(why) => return (StatusCode::INTERNAL_SERVER_ERROR, why).into_response(),
    }
    upgrade.on_upgrade(move |socket| serve(state, key, socket))
}

/// One stream, from its opening to its end: what the puppet says is
/// heard, and what is asked of it is sent. It ends when the puppet
/// ends it, or when this tool does: rule 5.
async fn serve(state: Shared, key: Key, mut socket: WebSocket) {
    let (link, mut sent) = Link::new();
    state.links.attach(key.clone(), link.clone());
    loop {
        tokio::select! {
            Some(command) = sent.recv() => {
                let Ok(text) = serde_json::to_string(&command) else { continue };
                if socket.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            heard = socket.recv() => match heard {
                Some(Ok(Message::Text(text))) => link.heard(text.as_str()),
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                // A ping is answered by the WebSocket itself.
                Some(Ok(_)) => {}
            },
            // Rule 5.
            () = link.closed() => {
                let _ = socket.send(Message::Close(None)).await;
                break;
            }
        }
    }
    state.links.detach(&key, &link);
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_link_knows_the_run_and_answers_each_command_once() {
        tokio::runtime::Builder::new_current_thread().build().expect("a runtime").block_on(async {
            let (link, mut sent) = Link::new();
            // The hello states the open run; an end of another run changes nothing.
            link.heard(&json!({ "type": "hello", "mode": "lazy", "run": { "id": "r", "request": { "type": "autonomous" }, "enqueued": [] } }).to_string());
            assert_eq!(link.run().as_deref(), Some("r"));
            link.heard(&json!({ "type": "ended", "run": "other", "cause": "end" }).to_string());
            assert_eq!(link.run().as_deref(), Some("r"));
            // Two commands in flight, answered out of order, each with its own.
            let (first, second) = (link.command(|id| Down::Autonomous { id }), link.command(|id| Down::End { id, run: "r".to_string() }));
            let answering = async {
                let (Some(Down::Autonomous { id: one }), Some(Down::End { id: other, .. })) = (sent.recv().await, sent.recv().await) else { panic!("two commands") };
                link.heard(&json!({ "type": "answer", "id": other, "error": "no" }).to_string());
                link.heard(&json!({ "type": "answer", "id": one, "ok": 7 }).to_string());
            };
            let (first, second, ()) = tokio::join!(first, second, answering);
            assert_eq!((first, second), (Ok(json!(7)), Err("no".to_string())));
            // The run ends; then the stream does, and nothing is answered any more.
            link.heard(&json!({ "type": "ended", "run": "r", "cause": "end" }).to_string());
            assert_eq!(link.run(), None);
            link.end();
            assert_eq!(link.command(|id| Down::Autonomous { id }).await, Err(ENDED.to_string()));
        });
    }

    #[test]
    fn a_puppet_has_one_stream_and_the_newer_stays() {
        let links = Links::default();
        let key: Key = ("t".to_string(), 0);
        let ((old, _old), (new, _new)) = (Link::new(), Link::new());
        links.attach(key.clone(), old.clone());
        links.attach(key.clone(), new.clone());
        assert!(old.inner().ended);
        // The lost one ending does not take the newer with it.
        links.detach(&key, &old);
        assert!(links.of(&key).is_some_and(|held| Arc::ptr_eq(&held, &new)));
        links.detach(&key, &new);
        assert!(links.of(&key).is_none());
    }
}
