//! What the program shares.

use std::sync::Arc;

use diverge_sdk::container_proxy::inside::Client;

use crate::daemon::Daemon;
use crate::protocol::Mode;
use crate::runs::Runs;

/// The container's own: which puppet it is, its client of the proxy
/// beside it, its connection to the daemon, and the run in progress.
pub struct State {
    /// Eager or lazy.
    pub mode: Mode,
    /// The proxy, as one client: the tools the puppet is served, the
    /// daemon, and a run of the puppet's own.
    pub client: Client,
    /// The connection to the daemon, kept.
    pub daemon: Daemon,
    /// The run in progress, and what is said of it to the tool.
    pub runs: Runs,
}

impl State {
    /// The state a puppet of `mode` starts with.
    pub fn new(mode: Mode) -> Self {
        State { mode, client: Client::default(), daemon: Daemon::default(), runs: Runs::default() }
    }
}

/// The state, shared.
pub type Shared = Arc<State>;
