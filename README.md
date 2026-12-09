# Puppeteer

A tool for [Diverge](https://github.com/divergenetwork/Diverge) that
deploys agents and controls them entirely: a puppet does nothing of
its own.

| image | folder | what it is |
|---|---|---|
| [`registry.diverge.network/diverge/puppeteer`](https://diverge.network/registry/diverge/puppeteer) | [`Puppeteer`](Puppeteer) | the tool an agent deploys puppets with, and controls them through |
| [`registry.diverge.network/diverge/puppeteer-agent`](https://diverge.network/registry/diverge/puppeteer-agent) | [`Puppeteer-Agent`](Puppeteer-Agent) | the puppet: an agent with no model, which does what the tool tells it and nothing else |

An agent that has the Puppeteer tool deploys a puppet with it. The
puppet is an agent like any other to everything else in Diverge: it
is served tools, it is sent messages, and it is asked for decisions.
What it does with each is not its own to say. It connects to the
tool that deployed it, over that tool's API, and from then on every
tool it calls and every word it answers is one the agent holding the
tool told it to.

## Releasing

Each image is released by hand, from Actions: **release puppeteer** or
**release puppeteer-agent**. The version is the `version` in the
image's own `Cargo.toml`.

## License

[MIT](LICENSE), © Objective Artificial Intelligence, Inc.
