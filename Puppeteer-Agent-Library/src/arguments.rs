//! The arguments a puppet is made with: the `arguments` of its
//! template. The Puppeteer tool writes both, when it makes the
//! template; no agent states them.

use diverge_sdk::shared::containers::dependencies::Template;
use serde::{Deserialize, Serialize};

// Every member is stated here and nowhere else: `--schema` prints this
// type's JSON Schema, which is the `schema` of each image's
// `.diverge/DIVERGE.md`, and `/register` reads the arguments as this
// type. An unknown member is refused.
//
// The doc comments here are the schema's descriptions.

/// The Puppeteer tool the puppet belongs to. That tool writes this
/// when it makes the puppet: nobody else has a reason to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Arguments {
    /// The Puppeteer tool this puppet belongs to, as a tool template:
    /// its image, what it gets and what it is made with. The puppet
    /// does what that tool tells it, and nothing else.
    pub puppeteer: Template,
}
