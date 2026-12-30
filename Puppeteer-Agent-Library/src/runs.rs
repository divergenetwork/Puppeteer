//! The run in progress, and what the tool is told of it.
//!
//! A puppet has at most one run open. Everything that happens to it
//! happens under one lock, and what the tool is told of it is said
//! under that same lock. So what the tool hears is in the order it
//! happened, and a stream that begins hears either the whole run in
//! its [`Up::Hello`] or each thing after it, and nothing twice.
//!
//! The rules:
//!
//! 1. **One run at a time.** A run while another is open is refused.
//! 2. **A run is open until it is ended**: by the tool, with an `end`
//!    command, by the proxy letting go of its stream, or because the
//!    puppet is refused its stream to the tool, and then nobody could
//!    ever end it. Nothing else ends it.
//! 3. **A message joins the open run**, and none joins when no run is
//!    open: the proxy keeps it, and starts the next run on it. A
//!    structured decision joins the open run only where a decision
//!    started it, and otherwise is refused the same.
//! 4. **What is said of a run with no stream open is not lost**: the
//!    next stream's hello states the open run in full.
//! 5. **A run of the puppet's own that was asked for is answered when
//!    a run begins.** The command that asked waits, for as long as it
//!    takes: its answer is that the run began, where the run that
//!    begins is the puppet's own, and that another began instead,
//!    where it is not. One asked for while a run is open is refused at
//!    once. A command that waits when its stream ends is answered by
//!    nobody: whoever sent it sees the stream end.
//! 6. **A puppet that is killed is dying from then, for good.** In a
//!    run, it is killed only with a notification, which is said in
//!    that run as a fatal one; in no run, only with none. The check
//!    and the dying are one step under the lock, so no run begins
//!    between them. A dying puppet begins no run, and its open run
//!    stays open: the program's end is what ends it.

use diverge_sdk::container_proxy::inside::agent::run::request::{Message, Request};
use diverge_sdk::provider::endpoints::containers::agents::run::server::response::AgenticLoopChunk;
use diverge_sdk::shared::containers::structured_decisions::Decision;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::{Mutex, mpsc, watch};

use crate::protocol::{Cause, Mode, Open, Up};

/// How many chunks a run holds for the proxy to take before an `emit`
/// waits.
const HELD: usize = 64;

/// A message that came with no run open: rule 3.
#[derive(Debug, PartialEq, Eq)]
pub struct Closed;

/// Why a run did not begin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// A run is open already: rule 1.
    Busy,
    /// The puppet is dying: rule 6.
    Dying,
}

/// The run in progress, and the stream it is told on.
pub struct Runs {
    inner: Mutex<Inner>,
    /// Whether a run is open, for whoever waits on it.
    open: watch::Sender<bool>,
    /// Whether the puppet is dying: rule 6. Set under the lock, and
    /// never unset.
    dying: AtomicBool,
}

/// What the lock protects.
#[derive(Default)]
struct Inner {
    /// The open run.
    run: Option<Run>,
    /// The stream to the tool, while one is open.
    up: Option<mpsc::UnboundedSender<Up>>,
    /// The commands that asked for a run of the puppet's own and wait
    /// for a run to begin, each by its id: rule 5.
    waiting: Vec<String>,
}

/// The open run.
struct Run {
    /// What the tool is told of it.
    told: Open,
    /// The way out for its chunks: the stream `/run` answered with.
    /// Dropped, that stream ends.
    out: mpsc::Sender<AgenticLoopChunk>,
}

impl Default for Runs {
    fn default() -> Self {
        Runs { inner: Mutex::default(), open: watch::Sender::new(false), dying: AtomicBool::new(false) }
    }
}

impl Inner {
    /// Say it to the tool, if a stream is open: rule 4 covers the rest.
    fn tell(&self, up: Up) {
        if let Some(stream) = &self.up {
            let _ = stream.send(up);
        }
    }
}

impl Runs {
    /// Whether a run is open, as something to wait on.
    pub fn watch(&self) -> watch::Receiver<bool> {
        self.open.subscribe()
    }

    /// Whether the puppet is dying: rule 6.
    pub fn dying(&self) -> bool {
        self.dying.load(Ordering::Acquire)
    }

    /// Begin a run on what `/run` was handed: its id, and the chunks
    /// it is to say. An error is rule 1, or rule 6.
    pub async fn begin(&self, request: Request) -> Result<(String, mpsc::Receiver<AgenticLoopChunk>), Refused> {
        let mut inner = self.inner.lock().await;
        if self.dying() {
            return Err(Refused::Dying);
        }
        if inner.run.is_some() {
            return Err(Refused::Busy);
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        let (out, chunks) = mpsc::channel(HELD);
        inner.tell(Up::Run { id: id.clone(), request: request.clone() });
        // Rule 5: told after the run is, so whoever is answered knows
        // of the run already.
        for command in std::mem::take(&mut inner.waiting) {
            inner.tell(Up::answer(
                command,
                match &request {
                    Request::Autonomous => Ok(json!({ "run": id })),
                    Request::Chat { .. } => Err("a chat run began before the run of the puppet's own did, so the puppet is in that run and not in one of its own".to_string()),
                    Request::StructuredDecisions(_) => Err("a structured decision's run began before the run of the puppet's own did, so the puppet is in that run and not in one of its own".to_string()),
                },
            ));
        }
        inner.run = Some(Run { told: Open { id: id.clone(), request, enqueued: Vec::new(), decisions: Vec::new() }, out });
        self.open.send_replace(true);
        Ok((id, chunks))
    }

    /// Messages for the open run: rule 3.
    pub async fn enqueue(&self, messages: Vec<Message>) -> Result<(), Closed> {
        let mut inner = self.inner.lock().await;
        let Some(run) = inner.run.as_mut() else {
            return Err(Closed);
        };
        run.told.enqueued.extend(messages.iter().cloned());
        let id = run.told.id.clone();
        inner.tell(Up::Enqueued { run: id, messages });
        Ok(())
    }

    /// A structured decision for the open run, where a decision started
    /// it: rule 3.
    pub async fn decide(&self, decision: Decision) -> Result<(), Closed> {
        let mut inner = self.inner.lock().await;
        let Some(run) = inner.run.as_mut().filter(|run| matches!(run.told.request, Request::StructuredDecisions(_))) else {
            return Err(Closed);
        };
        run.told.decisions.push(decision.clone());
        let id = run.told.id.clone();
        inner.tell(Up::Decided { run: id, decision });
        Ok(())
    }

    /// Say `chunk` in the run `id`. An error is a run that is not
    /// open, or one the proxy has let go of.
    pub async fn emit(&self, id: &str, chunk: AgenticLoopChunk) -> Result<(), String> {
        let out = match &self.inner.lock().await.run {
            Some(run) if run.told.id == id => run.out.clone(),
            _ => return Err(format!("no run {id} is open")),
        };
        // Outside the lock: the proxy takes chunks at its own pace.
        out.send(chunk).await.map_err(|_| format!("the run {id} was let go of"))
    }

    /// End the run `id`, for `cause`: rule 2. `false` is a run that is
    /// not open, and nothing done.
    pub async fn end(&self, id: &str, cause: Cause) -> bool {
        let mut inner = self.inner.lock().await;
        if inner.run.as_ref().is_none_or(|run| run.told.id != id) {
            return false;
        }
        // Its way out goes with it, which ends its stream.
        inner.run = None;
        inner.tell(Up::Ended { run: id.to_string(), cause });
        self.open.send_replace(false);
        true
    }

    /// The puppet may not reach the tool, so the open run, if there is
    /// one, would stay open for good: it is ended, and `why` is its last
    /// word, as a fatal notification. Rule 2.
    pub async fn refused(&self, why: &str) {
        let run = {
            let mut inner = self.inner.lock().await;
            let run = inner.run.take();
            self.open.send_replace(false);
            run
        };
        // Outside the lock: the proxy takes chunks at its own pace. The
        // run's way out goes with it, which ends its stream.
        if let (Some(run), Ok(last)) = (run, fatal(json!({ "kind": "unauthorized", "error": why }))) {
            let _ = run.out.send(last).await;
        }
    }

    /// A stream to the tool begins: the way to say things on it, and
    /// what is said on it, the hello first. Rule 4.
    pub async fn attach(&self, mode: Mode) -> (mpsc::UnboundedSender<Up>, mpsc::UnboundedReceiver<Up>) {
        let mut inner = self.inner.lock().await;
        let (up, said) = mpsc::unbounded_channel();
        let _ = up.send(Up::Hello { mode, run: inner.run.as_ref().map(|run| run.told.clone()) });
        inner.up = Some(up.clone());
        (up, said)
    }

    /// The stream to the tool is over. What waited on it is answered
    /// by nobody: rule 5.
    pub async fn detach(&self) {
        let mut inner = self.inner.lock().await;
        inner.up = None;
        inner.waiting.clear();
    }

    /// The command `command` asks for a run of the puppet's own, and
    /// waits for a run to begin: rule 5. An error is a run open
    /// already, and nothing waits.
    pub async fn await_own(&self, command: &str) -> Result<(), String> {
        let mut inner = self.inner.lock().await;
        if inner.run.is_some() {
            return Err("the puppet is in a run already, and begins one of its own only from none".to_string());
        }
        inner.waiting.push(command.to_string());
        Ok(())
    }

    /// The command `command` waits no longer: the run it asked for
    /// could not be asked for.
    pub async fn forget_own(&self, command: &str) {
        self.inner.lock().await.waiting.retain(|waiting| waiting != command);
    }

    /// Kill the puppet: rule 6. `notification` is what its fatal
    /// notification says. An error is a notification in no run, none
    /// in a run, or a puppet dying already, and nothing done.
    /// Otherwise the puppet is dying, and the notification has been
    /// said in its run, where it is in one: a run the proxy let go of
    /// at that moment has nobody to say it to, and the puppet is dying
    /// all the same.
    pub async fn kill(&self, notification: Option<Value>) -> Result<(), String> {
        let last = notification.map(fatal).transpose()?;
        let said = {
            let inner = self.inner.lock().await;
            if self.dying() {
                return Err("the puppet is dying already".to_string());
            }
            let said = match (&inner.run, last) {
                (Some(_), None) => return Err("the puppet is in a run, and one killed in a run says why in it: a notification is required".to_string()),
                (None, Some(_)) => return Err("the puppet is in no run, so there is none to say a notification in: it is killed in no run with no notification".to_string()),
                (Some(run), Some(last)) => Some((run.out.clone(), last)),
                (None, None) => None,
            };
            self.dying.store(true, Ordering::Release);
            said
        };
        // Outside the lock: the proxy takes chunks at its own pace.
        if let Some((out, last)) = said {
            let _ = out.send(last).await;
        }
        Ok(())
    }
}

/// The fatal notification that says `message`: a run's last word.
fn fatal(message: Value) -> Result<AgenticLoopChunk, String> {
    serde_json::from_value(json!({ "type": "notification", "is_fatal": true, "message": message })).map_err(|error| format!("that is not a notification: {error}"))
}

#[cfg(test)]
mod tests {
    use rmcp::model::ContentBlock;

    use super::*;

    fn message(key: &str) -> Message {
        Message { key: key.to_string(), content: vec![ContentBlock::text("hi")] }
    }

    #[test]
    fn a_run_is_one_at_a_time_and_told_in_order() {
        tokio::runtime::Builder::new_current_thread().build().expect("a runtime").block_on(async {
            let runs = Runs::default();
            // No run: nothing joins.
            assert_eq!(runs.enqueue(vec![message("a")]).await, Err(Closed));
            let (id, mut chunks) = runs.begin(Request::Chat { messages: vec![message("a")] }).await.expect("a run");
            assert_eq!(runs.begin(Request::Autonomous).await.err(), Some(Refused::Busy));
            assert_eq!(runs.enqueue(vec![message("b")]).await, Ok(()));
            // A stream that begins now hears the run in full, once.
            let (_up, mut said) = runs.attach(Mode::Lazy).await;
            let Some(Up::Hello { mode: Mode::Lazy, run: Some(open) }) = said.recv().await else { panic!("a hello") };
            assert_eq!((open.id.as_str(), open.enqueued.len()), (id.as_str(), 1));
            // And then each thing after it.
            assert_eq!(runs.enqueue(vec![message("c")]).await, Ok(()));
            assert!(matches!(said.recv().await, Some(Up::Enqueued { messages, .. }) if messages[0].key == "c"));
            // No chunk is said but one that is emitted, and only in the open run.
            assert!(runs.emit("other", crate::tests::said("no")).await.is_err());
            assert_eq!(runs.emit(&id, crate::tests::said("yes")).await, Ok(()));
            assert!(chunks.recv().await.is_some());
            // The end ends the stream, and is told.
            assert!(!runs.end("other", Cause::End).await);
            assert!(runs.end(&id, Cause::End).await);
            assert!(chunks.recv().await.is_none());
            assert_eq!(said.recv().await, Some(Up::Ended { run: id.clone(), cause: Cause::End }));
            assert!(!runs.end(&id, Cause::Dropped).await);
            assert!(!*runs.watch().borrow());
        });
    }

    #[test]
    fn a_run_ends_with_the_refusal_where_the_puppet_may_not_reach_the_tool() {
        tokio::runtime::Builder::new_current_thread().build().expect("a runtime").block_on(async {
            let runs = Runs::default();
            // In no run there is none to end.
            runs.refused("no").await;
            let (id, mut chunks) = runs.begin(Request::Chat { messages: vec![message("a")] }).await.expect("a run");
            runs.refused("ask first").await;
            let last = serde_json::to_value(chunks.recv().await.expect("a chunk")).expect("JSON");
            assert_eq!((&last["type"], &last["is_fatal"], &last["message"]["error"]), (&json!("notification"), &json!(true), &json!("ask first")));
            assert!(chunks.recv().await.is_none());
            assert!(!*runs.watch().borrow() && !runs.end(&id, Cause::End).await);
            // The next run begins as any does.
            assert!(runs.begin(Request::Autonomous).await.is_ok());
        });
    }

    #[test]
    fn a_decision_joins_only_a_decisions_run() {
        tokio::runtime::Builder::new_current_thread().build().expect("a runtime").block_on(async {
            let decision = |key: &str| -> Decision { serde_json::from_value(json!({ "key": key, "content": [], "questions": [{ "type": "noul", "id": "q", "instructions": [] }] })).expect("a decision") };
            let runs = Runs::default();
            let (_up, mut said) = runs.attach(Mode::Lazy).await;
            assert!(matches!(said.recv().await, Some(Up::Hello { run: None, .. })));
            // No run, and a chat run: refused.
            assert_eq!(runs.decide(decision("d")).await, Err(Closed));
            let (chat, _chunks) = runs.begin(Request::Chat { messages: vec![message("a")] }).await.expect("a run");
            assert!(matches!(said.recv().await, Some(Up::Run { .. })));
            assert_eq!(runs.decide(decision("d")).await, Err(Closed));
            assert!(runs.end(&chat, Cause::End).await);
            assert!(matches!(said.recv().await, Some(Up::Ended { .. })));
            // A decision's run: it joins, is told, and a hello states it.
            let (id, _chunks) = runs.begin(Request::StructuredDecisions(decision("d1"))).await.expect("a run");
            assert!(matches!(said.recv().await, Some(Up::Run { .. })));
            assert_eq!(runs.decide(decision("d2")).await, Ok(()));
            assert_eq!(said.recv().await, Some(Up::Decided { run: id.clone(), decision: decision("d2") }));
            let (_again, mut hello) = runs.attach(Mode::Lazy).await;
            let Some(Up::Hello { run: Some(open), .. }) = hello.recv().await else { panic!("a hello of the run") };
            assert_eq!(open.decisions.iter().map(|decision| decision.key.as_str()).collect::<Vec<_>>(), ["d2"]);
        });
    }

    #[test]
    fn a_run_of_its_own_is_answered_when_a_run_begins() {
        tokio::runtime::Builder::new_current_thread().build().expect("a runtime").block_on(async {
            let runs = Runs::default();
            let (_up, mut said) = runs.attach(Mode::Eager).await;
            assert!(matches!(said.recv().await, Some(Up::Hello { run: None, .. })));
            // Two ask and wait; the run of its own begins, and both are told, after the run is.
            assert_eq!(runs.await_own("1").await, Ok(()));
            assert_eq!(runs.await_own("2").await, Ok(()));
            let (id, _chunks) = runs.begin(Request::Autonomous).await.expect("a run");
            assert!(matches!(said.recv().await, Some(Up::Run { request: Request::Autonomous, .. })));
            for command in ["1", "2"] {
                assert_eq!(said.recv().await, Some(Up::answer(command.to_string(), Ok(json!({ "run": id })))));
            }
            // In a run, nothing is asked for, and nothing waits.
            assert!(runs.await_own("3").await.is_err());
            assert!(runs.end(&id, Cause::End).await);
            assert!(matches!(said.recv().await, Some(Up::Ended { .. })));
            // Another run begins first: whoever waited is told it did not happen.
            assert_eq!(runs.await_own("4").await, Ok(()));
            let (_chat, _chunks) = runs.begin(Request::Chat { messages: vec![message("a")] }).await.expect("a run");
            assert!(matches!(said.recv().await, Some(Up::Run { .. })));
            assert!(matches!(said.recv().await, Some(Up::Answer { id, outcome: crate::protocol::Outcome::Error(why) }) if id == "4" && why.contains("a chat run began")));
            // One that could not be asked for waits no longer.
            runs.forget_own("4").await;
        });
    }

    #[test]
    fn a_puppet_is_killed_with_a_notification_in_a_run_and_with_none_in_none() {
        tokio::runtime::Builder::new_current_thread().build().expect("a runtime").block_on(async {
            // In no run: a notification is the error, and the puppet lives.
            let runs = Runs::default();
            assert!(runs.kill(Some(json!("why"))).await.is_err_and(|why| why.contains("is in no run")));
            assert!(!runs.dying());
            assert_eq!(runs.kill(None).await, Ok(()));
            assert!(runs.dying());
            // Dying, it begins no run, and is not killed twice.
            assert_eq!(runs.begin(Request::Autonomous).await.err(), Some(Refused::Dying));
            assert!(runs.kill(None).await.is_err_and(|why| why.contains("dying already")));
            // In a run: none is the error, and the puppet lives.
            let runs = Runs::default();
            let (id, mut chunks) = runs.begin(Request::Autonomous).await.expect("a run");
            assert!(runs.kill(None).await.is_err_and(|why| why.contains("a notification is required")));
            assert!(!runs.dying());
            // With one, it is said as fatal, and the run stays open.
            assert_eq!(runs.kill(Some(json!({ "why": "done" }))).await, Ok(()));
            assert!(runs.dying());
            let last = serde_json::to_value(chunks.recv().await.expect("a chunk")).expect("JSON");
            assert_eq!((&last["type"], &last["is_fatal"], &last["message"]), (&json!("notification"), &json!(true), &json!({ "why": "done" })));
            assert!(*runs.watch().borrow());
            assert_eq!(runs.emit(&id, crate::tests::said("more")).await, Ok(()));
        });
    }
}
