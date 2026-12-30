//! The civilization, as the tool reaches it: one connection, kept.
//!
//! The proxy beside the program carries the civilization's whole protocol
//! over one WebSocket, and any number of requests share it, each a
//! scope of its own. So the connection is dialled once and kept, and
//! not once for every call.

use std::fmt::Display;
use std::future::Future;

use diverge_sdk::civilization::client::one_shot::Error;
use diverge_sdk::civilization::client::stream::OpenError;
use diverge_sdk::container_proxy::inside::Client;
use diverge_sdk::wire::client::handle::Handle;
use tokio::sync::Mutex;

use crate::fault::Fault;

/// The connection to the civilization: dialled on first use, and again when
/// an ask finds it gone.
#[derive(Default)]
pub struct Civilization {
    handle: Mutex<Option<Handle>>,
}

impl Civilization {
    /// The connection held, or a new one dialled. One dial at a time:
    /// callers that find none wait for the one that is dialling, and
    /// share what it made.
    async fn handle(&self, client: &Client) -> Result<Handle, Fault> {
        let mut held = self.handle.lock().await;
        if let Some(handle) = held.as_ref() {
            return Ok(handle.clone());
        }
        let handle = client.civilization().await.map_err(|error| Fault::Settled(format!("the civilization could not be reached: {error}")))?;
        *held = Some(handle.clone());
        Ok(handle)
    }

    /// Ask the civilization one thing: `ask`, handed the connection. The
    /// rules:
    ///
    /// 1. The connection kept is tried first.
    /// 2. A request that could not be sent on it has reached nobody: the
    ///    connection is gone. It is forgotten, a new one dialled, and
    ///    the request sent on that, once.
    /// 3. One that was sent and not answered is [`Fault::Lost`], and is
    ///    not sent again.
    pub async fn ask<T, Q: Display, A: Display, O>(&self, client: &Client, ask: impl Fn(Handle) -> O) -> Result<T, Fault>
    where
        O: Future<Output = Result<T, Error<Q, A>>>,
    {
        // Rule 1.
        let mut answered = ask(self.handle(client).await?).await;
        if let Err(Error::Send(_)) = answered {
            // Rule 2.
            *self.handle.lock().await = None;
            answered = ask(self.handle(client).await?).await;
        }
        answered.map_err(|error| match error {
            Error::Send(_) | Error::Request(_) => Fault::Settled(format!("the civilization could not be asked: {error}")),
            // Rule 3.
            _ => Fault::Lost(format!("the civilization was asked, and its answer could not be read, so it may have been done: {error}")),
        })
    }

    /// Open a request that is answered as a stream: `open`, handed the
    /// connection. One that does not open has reached nobody, so it is
    /// opened once more on a new connection, as [`ask`](Self::ask) does.
    pub async fn open<T, Q: Display, O>(&self, client: &Client, open: impl Fn(Handle) -> O) -> Result<T, Fault>
    where
        O: Future<Output = Result<T, OpenError<Q>>>,
    {
        let mut opened = open(self.handle(client).await?).await;
        if let Err(OpenError::Send(_)) = opened {
            *self.handle.lock().await = None;
            opened = open(self.handle(client).await?).await;
        }
        opened.map_err(|error| Fault::Settled(format!("the civilization could not be asked: {error}")))
    }
}
