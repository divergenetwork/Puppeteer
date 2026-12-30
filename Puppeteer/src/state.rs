//! What every tool call shares.

use std::collections::HashSet;
use std::sync::Arc;

use diverge_sdk::container_proxy::inside::Client;
use tokio::sync::{Mutex, Notify, SetOnce};

use crate::civilization::Civilization;
use crate::link::Links;
use crate::store::Store;

/// The container's own: its client of the proxy beside it, its
/// database's pool, its connection to the civilization, the streams its
/// puppets have open to it, and what wakes its clock.
#[derive(Default)]
pub struct State {
    /// The id of this tool's own template, once it is registered: see
    /// [`register`](crate::register).
    pub own: SetOnce<String>,
    /// The proxy, as one client: Postgres, and the way to the civilization.
    pub client: Client,
    /// The puppets.
    pub store: Store,
    /// The connection to the civilization, kept.
    pub civilization: Civilization,
    /// The names of the unfinished puppets no clean-up touches: those
    /// being made now, and those the civilization would not delete. See
    /// [`tools`](crate::tools).
    pub spared: Mutex<HashSet<String>>,
    /// The streams the puppets have open to this tool.
    pub links: Links,
    /// Told when something comes into a queue, and when an agent is
    /// muted or muted no longer: the clock that sends the notices
    /// sleeps until the right one. See [`notices`](crate::notices).
    pub wake: Notify,
}

/// The state, shared.
pub type Shared = Arc<State>;
