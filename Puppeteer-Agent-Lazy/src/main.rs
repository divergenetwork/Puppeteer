//! The lazy puppet: a Diverge agent that does nothing of its own.
//! It runs while something holds it, holds its stream to the
//! tool only while a run is open, and begins no run of its own.
//!
//! Everything it is, is the library's: this crate is its mode, its
//! name and its image.

use puppeteer_agent_library::Mode;

/// The image's name. The same as `name` in `.diverge/DIVERGE.md`.
const NAME: &str = "puppeteer-agent-lazy";

fn main() {
    puppeteer_agent_library::run(Mode::Lazy, NAME);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The image's `.diverge/DIVERGE.md` is one Diverge accepts, and
    /// says what the program says: its name, its mode, and the schema
    /// of its arguments.
    #[test]
    fn the_document_agrees_with_the_program() {
        puppeteer_agent_library::agrees(include_str!("../.diverge/DIVERGE.md"), NAME, Mode::Lazy);
    }
}
