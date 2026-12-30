# Puppeteer

A tool for [Diverge](https://github.com/divergenetwork/Diverge) that
deploys agents and controls them entirely: a puppet does nothing of
its own.

| image | folder | what it is |
|---|---|---|
| [`registry.diverge.network/diverge/puppeteer`](https://diverge.network/registry/diverge/puppeteer) | [`Puppeteer`](Puppeteer) | the tool an agent deploys puppets with, and controls them through |
| [`registry.diverge.network/diverge/puppeteer-agent-eager`](https://diverge.network/registry/diverge/puppeteer-agent-eager) | [`Puppeteer-Agent-Eager`](Puppeteer-Agent-Eager) | the puppet that is kept running |
| [`registry.diverge.network/diverge/puppeteer-agent-lazy`](https://diverge.network/registry/diverge/puppeteer-agent-lazy) | [`Puppeteer-Agent-Lazy`](Puppeteer-Agent-Lazy) | the puppet that runs while something holds it |

[`Puppeteer-Agent-Library`](Puppeteer-Agent-Library) is no image: it is
everything the two puppets are, and the protocol they speak with the
tool. Each puppet is its mode, its name and its image, and nothing
more. There are two because how an agent is kept running is its
image's to say, and no template says another.

## Using it

Give an agent the [Puppeteer tool](Puppeteer/.diverge/DIVERGE.md): its
page says how, and what the agent can then do. You make no puppet
yourself: the tool makes each one, for the agent that asks.

- **A puppet is an agent like any other** to everything else on the
  civilization: it has tools, it is sent messages, and it is asked for
  decisions.
- **It does only what the agent that made it has it do**: say
  something in its run, call one of its tools, answer a decision, end
  the run.
- **Its tools are given by the Puppeteer**, by their templates' ids, and
  the Puppeteer's own `authorizer` says which it may give.
- **The Puppeteer is its puppets' `authorizer`**, and lets a puppet do one
  thing: open its stream to the Puppeteer.

| | eager | lazy |
|---|---|---|
| its container | kept running | runs while something holds it |
| can be had to call a tool | in a run | in a run |
| can begin a run of its own | yes | no |

What follows is for building and releasing the images.

## The protocol

Every message is text: one JSON object with a `type`. It is stated in
full in [`protocol.rs`](Puppeteer-Agent-Library/src/protocol.rs).

What the puppet says:

| `type` | members | when |
|---|---|---|
| `hello` | `mode`; `run`: the open run in full, or `null` | first, on every connection |
| `run` | `id`, `request` | a run began |
| `enqueued` | `run`, `messages` | messages joined the open run |
| `decided` | `run`, `decision` | a structured decision joined the open run |
| `ended` | `run`, `cause`: `end` or `dropped` | the run is over |
| `answer` | `id`; `ok` or `error` | the one answer to a command |

What the tool says. Each is a command, with an `id` the tool chooses,
and gets exactly one `answer`:

| `type` | members | what the puppet does |
|---|---|---|
| `emit` | `run`, `chunk` | says that chunk in that run |
| `end` | `run` | ends that run |
| `autonomous` | | eager: asks for a run of its own, and answers when a run begins. Lazy: refuses |
| `kill` | `notification`, in a run only | says the notification in its run as a fatal one, answers, and ends its program when the stream ends |
| `list_tools` | `params`, optional | MCP `tools/list`, as itself |
| `call_tool` | `params` | MCP `tools/call`, as itself |
| `list_resources` | `params`, optional | MCP `resources/list`, as itself |
| `read_resource` | `params` | MCP `resources/read`, as itself |

`emit`, `end`, `autonomous` and `kill` are done in the order they arrive. The
MCP commands run beside each other, and are answered as each is done.
`autonomous` is answered when a run begins, however long that takes:
`ok` where it is the puppet's own, and an error where another run
began instead.

## Releasing

Each image is released by hand, from Actions: **release puppeteer**,
**release puppeteer-agent-eager** or **release puppeteer-agent-lazy**.
The version is the `version` in the image's own `Cargo.toml`.

The tool names the two puppets' images by digest, so the puppets are
released first, and the tool after them with their digests in it. They
are `EAGER` and `LAZY` in `Puppeteer/src/puppet.rs`. A puppet is made
of the image its tool was built with, whatever has been released
since.

## License

[MIT](LICENSE), © Objective Artificial Intelligence, Inc.
