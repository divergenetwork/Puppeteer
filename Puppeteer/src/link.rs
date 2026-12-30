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
//! 1. **Only a puppet this tool made opens one.** The civilization states
//!    who is calling, in a header no caller writes: an agent, by its
//!    template and its number. One that is no puppet of this tool's is
//!    refused: see [`Store::knows`](crate::store::Store::knows).
//! 2. **A puppet has one stream.** One that opens another has lost
//!    the first: the new one takes its place.
//! 3. **The puppet says which run it is in, and what it was handed
//!    for it**: its hello states the open run, and it says when one
//!    begins and when one ends. So this tool knows what kind of run it
//!    is, a chat, a structured decision or a run of the puppet's own,
//!    and the questions of each decision it was handed: the one that
//!    started it, and each that joined it.
//! 4. **A command is answered once, or the stream ended.** Each is
//!    sent with an id of its own and waits for the answer with that
//!    id, so any number are in flight at once. A stream that ends
//!    answers none of them: each fails, saying so.
//! 5. **This tool ends a stream only of a puppet it killed.** The
//!    puppet has answered that it is dying, and ends its program when
//!    its stream ends: see the protocol's rule 7. Every other stream
//!    is the puppet's to end.
//! 6. **What a puppet is handed is kept as it is heard**, in its
//!    queue: see [`queue`](crate::queue). Each thing has its place in
//!    its run, counted as the puppet says it, so a hello that states
//!    the run again keeps nothing twice. Nothing more of the stream is
//!    heard until it is kept, and what cannot be kept ends the stream:
//!    the puppet opens another, and its hello states the run again.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse as _, Response};
use diverge_sdk::container_proxy::inside::agent::run::request::Request;
use diverge_sdk::shared::containers::structured_decisions::Decision;
use puppeteer_agent_library::protocol::{Down, Outcome, PATH, Up};
use serde_json::Value;
use tokio::sync::{Mutex, Notify, mpsc, oneshot};

use crate::caller;
use crate::queue::{self, Item};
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
    /// The decisions that joined it after it began, in order.
    pub decisions: Vec<Decision>,
    /// The keys of the decisions it was handed that have been
    /// answered.
    pub answered: Vec<String>,
    /// How many things the puppet was handed in it so far: the place
    /// of the next. Rule 6.
    pub taken: u64,
}

/// What was heard that the queues are to know: rule 6.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Heard {
    /// The puppet is in the run `open` and no other, or in none.
    Only {
        /// The run it is in.
        open: Option<String>,
    },
    /// What the puppet was handed in the run `run`, each by its place
    /// in it.
    Handed {
        /// The run.
        run: String,
        /// Each thing, by its place.
        items: Vec<(u64, Item)>,
    },
}

/// `items`, each at its place, the first at `from`.
fn placed(from: u64, items: impl IntoIterator<Item = Item>) -> Vec<(u64, Item)> {
    (from..).zip(items).collect()
}

impl Running {
    /// Every decision the run was handed: the one that started it, then
    /// each that joined it.
    pub fn handed(&self) -> Vec<&Decision> {
        let first = match &self.request {
            Request::StructuredDecisions(decision) => Some(decision),
            _ => None,
        };
        first.into_iter().chain(&self.decisions).collect()
    }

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

    /// The run the puppet is in, by its id: rule 3.
    pub async fn run(&self) -> Option<String> {
        self.inner.lock().await.run.as_ref().map(|running| running.id.clone())
    }

    /// The run the puppet is in, with what it was handed for it: rule
    /// 3.
    pub async fn running(&self) -> Option<Running> {
        self.inner.lock().await.run.clone()
    }

    /// The decision `key` of the run `id` has been answered.
    pub async fn answered(&self, id: &str, key: &str) {
        if let Some(running) = self.inner.lock().await.run.as_mut().filter(|running| running.id == id) {
            running.answered.push(key.to_string());
        }
    }

    /// One thing the puppet said: rule 3, and an answer handed to
    /// whoever waits for it. Text that is not the protocol's is not
    /// heard. The answer is what the queues are to know of it, in
    /// order: rule 6.
    pub(crate) async fn heard(&self, text: &str) -> Vec<Heard> {
        let Ok(said) = serde_json::from_str::<Up>(text) else {
            return Vec::new();
        };
        let mut inner = self.inner.lock().await;
        match said {
            // A hello of the run already known leaves what is known of
            // it, and states everything the run was handed.
            Up::Hello { run, .. } => {
                let mut heard = vec![Heard::Only { open: run.as_ref().map(|open| open.id.clone()) }];
                let running = run.map(|open| {
                    let joined = open.decisions.iter().cloned().map(Item::StructuredDecisions);
                    let items = placed(0, Item::handed(&open.request).into_iter().chain(open.enqueued.into_iter().map(Item::Chat)).chain(joined));
                    let answered = inner.run.as_ref().filter(|running| running.id == open.id).map(|running| running.answered.clone()).unwrap_or_default();
                    heard.push(Heard::Handed { run: open.id.clone(), items: items.clone() });
                    Running { answered, id: open.id, request: open.request, decisions: open.decisions, taken: items.len() as u64 }
                });
                inner.run = running;
                heard
            }
            Up::Run { id, request } => {
                let items = placed(0, Item::handed(&request));
                inner.run = Some(Running { id: id.clone(), request, decisions: Vec::new(), answered: Vec::new(), taken: items.len() as u64 });
                vec![Heard::Only { open: Some(id.clone()) }, Heard::Handed { run: id, items }]
            }
            Up::Enqueued { run, messages } => match inner.run.as_mut().filter(|running| running.id == run) {
                Some(running) => {
                    let items = placed(running.taken, messages.into_iter().map(Item::Chat));
                    running.taken += items.len() as u64;
                    vec![Heard::Handed { run, items }]
                }
                // Messages of a run the puppet is not in join none.
                None => Vec::new(),
            },
            Up::Decided { run, decision } => match inner.run.as_mut().filter(|running| running.id == run) {
                Some(running) => {
                    let items = placed(running.taken, [Item::StructuredDecisions(decision.clone())]);
                    running.taken += 1;
                    running.decisions.push(decision);
                    vec![Heard::Handed { run, items }]
                }
                // A decision of a run the puppet is not in joins none.
                None => Vec::new(),
            },
            Up::Ended { run, .. } => {
                if inner.run.as_ref().is_some_and(|running| running.id == run) {
                    inner.run = None;
                    return vec![Heard::Only { open: None }];
                }
                Vec::new()
            }
            Up::Answer { id, outcome } => {
                if let Some(waiting) = inner.waiting.remove(&id) {
                    let _ = waiting.send(outcome);
                }
                Vec::new()
            }
        }
    }

    /// The stream has ended: nothing waits on it any more. Rule 4.
    async fn end(&self) {
        let mut inner = self.inner.lock().await;
        inner.ended = true;
        inner.run = None;
        inner.waiting.clear();
    }

    /// End the stream: rule 5. Nothing is asked on it from now, and
    /// whoever serves it closes it.
    pub async fn close(&self) {
        self.end().await;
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
            let mut inner = self.inner.lock().await;
            if inner.ended {
                return Err(ENDED.to_string());
            }
            inner.waiting.insert(id.clone(), answer);
        }
        if self.down.send(made(id.clone())).is_err() {
            self.inner.lock().await.waiting.remove(&id);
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
    /// The stream of the puppet `key`, where it has one open.
    pub async fn of(&self, key: &Key) -> Option<Arc<Link>> {
        self.0.lock().await.get(key).cloned()
    }

    /// The puppet `key` opened `link`: rule 2.
    async fn attach(&self, key: Key, link: Arc<Link>) {
        let lost = self.0.lock().await.insert(key, link);
        if let Some(lost) = lost {
            lost.end().await;
        }
    }

    /// The stream `link` of the puppet `key` has ended. One that has
    /// been replaced already leaves the newer where it is.
    async fn detach(&self, key: &Key, link: &Arc<Link>) {
        link.end().await;
        let mut held = self.0.lock().await;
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
    let (template, index, name) = match caller::puppet(&headers) {
        Ok(caller) => caller,
        Err(why) => return (StatusCode::FORBIDDEN, why).into_response(),
    };
    match state.store.knows(&state.client, &template, index, name.as_deref()).await {
        Ok(true) => {}
        Ok(false) => return (StatusCode::FORBIDDEN, "this tool made no such puppet").into_response(),
        Err(why) => return (StatusCode::INTERNAL_SERVER_ERROR, why).into_response(),
    }
    // No limit on a message: the civilization's own, 64 MiB for each message
    // a puppet is handed, is the only one, and a hello states a whole run.
    upgrade.max_message_size(usize::MAX).max_frame_size(usize::MAX).on_upgrade(move |socket| serve(state, (template, index), socket))
}

/// Keep what was heard of the puppet `key`: rule 6. Something new in
/// its queue wakes the clock that tells the agent it is of.
async fn keep(state: &Shared, key: &Key, heard: Vec<Heard>) -> Result<(), String> {
    if heard.is_empty() {
        return Ok(());
    }
    let pool = state.store.pool(&state.client).await?;
    for heard in heard {
        match heard {
            Heard::Only { open } => queue::tidy(pool, key, open.as_deref()).await?,
            Heard::Handed { run, items } => {
                if queue::keep(pool, key, &run, &items).await? > 0 {
                    state.wake.notify_one();
                }
            }
        }
    }
    Ok(())
}

/// One stream, from its opening to its end: what the puppet says is
/// heard, and what is asked of it is sent. It ends when the puppet
/// ends it, when this tool does, rule 5, or when what the puppet was
/// handed cannot be kept, rule 6.
async fn serve(state: Shared, key: Key, mut socket: WebSocket) {
    let (link, mut sent) = Link::new();
    state.links.attach(key.clone(), link.clone()).await;
    loop {
        tokio::select! {
            Some(command) = sent.recv() => {
                let Ok(text) = serde_json::to_string(&command) else { continue };
                if socket.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            heard = socket.recv() => match heard {
                Some(Ok(Message::Text(text))) => {
                    // Rule 6.
                    if keep(&state, &key, link.heard(text.as_str()).await).await.is_err() {
                        break;
                    }
                }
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
    state.links.detach(&key, &link).await;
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
            link.heard(&json!({ "type": "hello", "mode": "lazy", "run": { "id": "r", "request": { "type": "autonomous" }, "enqueued": [] } }).to_string()).await;
            assert_eq!(link.run().await.as_deref(), Some("r"));
            link.heard(&json!({ "type": "ended", "run": "other", "cause": "end" }).to_string()).await;
            assert_eq!(link.run().await.as_deref(), Some("r"));
            // Two commands in flight, answered out of order, each with its own.
            let (first, second) = (link.command(|id| Down::Autonomous { id }), link.command(|id| Down::End { id, run: "r".to_string() }));
            let answering = async {
                let (Some(Down::Autonomous { id: one }), Some(Down::End { id: other, .. })) = (sent.recv().await, sent.recv().await) else { panic!("two commands") };
                link.heard(&json!({ "type": "answer", "id": other, "error": "no" }).to_string()).await;
                link.heard(&json!({ "type": "answer", "id": one, "ok": 7 }).to_string()).await;
            };
            let (first, second, ()) = tokio::join!(first, second, answering);
            assert_eq!((first, second), (Ok(json!(7)), Err("no".to_string())));
            // The run ends; then the stream does, and nothing is answered any more.
            link.heard(&json!({ "type": "ended", "run": "r", "cause": "end" }).to_string()).await;
            assert_eq!(link.run().await, None);
            link.end().await;
            assert_eq!(link.command(|id| Down::Autonomous { id }).await, Err(ENDED.to_string()));
        });
    }

    #[test]
    fn what_a_puppet_is_handed_has_its_place_in_its_run() {
        tokio::runtime::Builder::new_current_thread().build().expect("a runtime").block_on(async {
            let (link, _sent) = Link::new();
            let message = |key: &str| json!({ "key": key, "content": [{ "type": "text", "text": key }] });
            let item = |key: &str| serde_json::from_value::<Item>(json!({ "type": "chat", "key": key, "content": [{ "type": "text", "text": key }] })).expect("a message");
            // A run begins on two messages: the puppet is in it and no other, and each has its place.
            let heard = link.heard(&json!({ "type": "run", "id": "r", "request": { "type": "chat", "messages": [message("a"), message("b")] } }).to_string()).await;
            assert_eq!(heard, vec![Heard::Only { open: Some("r".to_string()) }, Heard::Handed { run: "r".to_string(), items: vec![(0, item("a")), (1, item("b"))] }]);
            // What joins it is placed after them; what joins another run joins none.
            assert_eq!(link.heard(&json!({ "type": "enqueued", "run": "r", "messages": [message("c")] }).to_string()).await, vec![Heard::Handed { run: "r".to_string(), items: vec![(2, item("c"))] }]);
            assert!(link.heard(&json!({ "type": "enqueued", "run": "other", "messages": [message("x")] }).to_string()).await.is_empty());
            // A hello states the whole run again, at the same places, and the next to join is placed after it.
            let heard = link.heard(&json!({ "type": "hello", "mode": "lazy", "run": { "id": "r", "request": { "type": "chat", "messages": [message("a"), message("b")] }, "enqueued": [message("c")] } }).to_string()).await;
            assert_eq!(heard, vec![Heard::Only { open: Some("r".to_string()) }, Heard::Handed { run: "r".to_string(), items: vec![(0, item("a")), (1, item("b")), (2, item("c"))] }]);
            assert_eq!(link.heard(&json!({ "type": "enqueued", "run": "r", "messages": [message("d")] }).to_string()).await, vec![Heard::Handed { run: "r".to_string(), items: vec![(3, item("d"))] }]);
            // The run ends: the puppet is in none. An answer is nothing to keep.
            assert_eq!(link.heard(&json!({ "type": "ended", "run": "r", "cause": "end" }).to_string()).await, vec![Heard::Only { open: None }]);
            assert!(link.heard(&json!({ "type": "answer", "id": "0", "ok": null }).to_string()).await.is_empty());
            // A run of the puppet's own is handed nothing, and what joins it is placed from 0.
            let heard = link.heard(&json!({ "type": "run", "id": "o", "request": { "type": "autonomous" } }).to_string()).await;
            assert_eq!(heard, vec![Heard::Only { open: Some("o".to_string()) }, Heard::Handed { run: "o".to_string(), items: Vec::new() }]);
            assert_eq!(link.heard(&json!({ "type": "enqueued", "run": "o", "messages": [message("e")] }).to_string()).await, vec![Heard::Handed { run: "o".to_string(), items: vec![(0, item("e"))] }]);
        });
    }

    #[test]
    fn a_puppet_has_one_stream_and_the_newer_stays() {
        tokio::runtime::Builder::new_current_thread().build().expect("a runtime").block_on(async {
            let links = Links::default();
            let key: Key = ("t".to_string(), 0);
            let ((old, _old), (new, _new)) = (Link::new(), Link::new());
            links.attach(key.clone(), old.clone()).await;
            links.attach(key.clone(), new.clone()).await;
            assert!(old.inner.lock().await.ended);
            // The lost one ending does not take the newer with it.
            links.detach(&key, &old).await;
            assert!(links.of(&key).await.is_some_and(|held| Arc::ptr_eq(&held, &new)));
            links.detach(&key, &new).await;
            assert!(links.of(&key).await.is_none());
        });
    }
}
