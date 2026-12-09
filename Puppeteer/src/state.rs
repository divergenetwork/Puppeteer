//! What every tool call shares.

use std::sync::Arc;

use diverge_sdk::container_proxy::inside::Client;

use crate::daemon::Daemon;
use crate::link::Links;
use crate::store::Store;

/// The container's own: its client of the proxy beside it, its
/// database's pool, its connection to the daemon, and the streams its
/// puppets have open to it.
#[derive(Default)]
pub struct State {
    /// The proxy, as one client: Postgres, and the way to the daemon.
    pub client: Client,
    /// The puppets.
    pub store: Store,
    /// The connection to the daemon, kept.
    pub daemon: Daemon,
    /// The streams the puppets have open to this tool.
    pub links: Links,
}

/// The state, shared.
pub type Shared = Arc<State>;
