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

**The tool makes, lists and deletes puppets, has one make an MCP
exchange, has one say something in its run, ends a run, has an eager
puppet begin one of its own, and keeps what each puppet is handed in a
queue its agent reads.** The two puppets are whole.

## The tool

An agent declares [`Puppeteer`](Puppeteer) among its dependencies, with
no arguments and nothing beyond its image. It is one tool for every
agent that declares it so, and each agent has its own puppets there.

| tool | what it does |
|---|---|
| `create_puppet` | makes a puppet for the calling agent: `mode` (`eager` or `lazy`), and optionally `dependencies`, `extra_memory`, `extra_disk`. It answers the puppet's `template` and `index` |
| `list_puppets` | the calling agent's puppets, each with the tools it depends on, whether it is running, whether it is in a run and of what kind, and how many things are in its queue |
| `get_puppet_arguments` | everything one was made with: this tool as the puppet declares it, and the tools it depends on |
| `delete_puppet` | deletes one, by its `template` and `index` |
| `list_tools` | the tools a puppet is served, as the puppet sees them |
| `call_tool` | has a puppet call one of them, in the run it is in |
| `list_resources` | the resources a puppet is served |
| `read_resource` | has a puppet read one of them |
| `send_text_content` | has a puppet say text, as its answer |
| `send_reasoning` | has a puppet say text, as its reasoning |
| `send_image_content` | has a puppet produce an image |
| `send_audio_content` | has a puppet produce audio |
| `send_refusal` | has a puppet say text, as a refusal |
| `send_structured_decision` | has a puppet answer the decision it was handed |
| `send_notification` | has a puppet put a note in its run, never a fatal one |
| `end_run` | ends the run a puppet is in |
| `start_autonomous_run` | has an eager puppet begin a run of its own, and answers when it has |
| `kill_puppet` | ends a puppet's program, as a crash does, with a fatal notification where it is in a run |
| `read_messages` | reads what a puppet was handed, from its queue: first in, first out, `count` at most |
| `mute` | holds back the messages that tell the calling agent of its queues, for up to 24 hours |
| `unmute` | ends that mute |

A puppet has no name: it is known as the daemon knows it, by its
template's id and its index among the agents of that template.

**The puppet itself makes each MCP exchange**, when this tool tells it to over its stream, so what is asked sees the puppet as its caller. Several are made at once.

**A puppet is reached only while its stream is open.** An eager puppet's always is. A lazy puppet's is only while it is in a run.

**`call_tool` is made only in a run**, of either puppet: a puppet in none is its error. The call is said in the run as it is made, and the tool's response when it comes, so both are in the puppet's log as any agent's tool call is.

**A list that changes is not told.** It is asked for again.

**Every `send_` tool says one chunk in the run the puppet is in.** A puppet in no run is its error, and nothing is said. None of them ends the run.

**`send_structured_decision` is said only as the answer to one.** The puppet's run is one it was handed a structured decision for, the answers are held to that decision's questions, and they are said once. Anything else is its error, and nothing is said.

**A run stays open until `end_run` ends it.** A puppet ends none itself.

**Only an eager puppet begins a run of its own, and only from no run.** `start_autonomous_run` answers when the puppet is in that run, with no time limit, and is an error where another run began first.

**`kill_puppet` ends a puppet's program, and deletes nothing.** The daemon takes it as any agent whose container exited on its own: an eager puppet is started again, and a lazy one is down until it is next handed something. A puppet in a run is killed only with a notification, which it says in that run as a fatal one; a puppet in no run, only with none. Anything else is its error, and the puppet lives.

A puppet is deleted only while it is in no run. An eager puppet is
deleted as a lazy one is: the daemon keeps it running no longer, and
stops it. Its queue is deleted with it.

### What a puppet is handed

Everything a puppet is handed is kept in its queue, in the tool's
database: each message of a chat, each message that joins a run, and
each structured decision.

**`read_messages` reads a queue first in, first out, and each thing once.** `count` is how many are read at most, 1 where absent. A queue is read whether or not its puppet is reached.

**A puppet says a thing back as it is read**, where it is still in the run the thing came in, and not before. That is where the puppet's log has what it was handed, and what whoever sent it and watches is answered with first. What came in a run that is over is read all the same, and said back nowhere.

**The agent is told that a queue holds something by a message**, exactly this and nothing else, with one line for each of its puppets that has something new:

```text
<Puppeteer>
Puppet {template}.{index} has {n} messages in its queue
</Puppeteer>
```

**At most one such message every 60 seconds.** The first thing to come when none was sent in that time is told at once. Whatever comes before the time is up is told in one message, when it is up. `{n}` is everything that puppet's queue holds then.

**`mute` holds the messages back**, for up to 24 hours from when it is asked. What came meanwhile is told in one message when the mute ends, or at `unmute`. A mute asked for during a mute takes its place. A mute holds nothing back from a queue, and nothing from being read.

**A message that falls due while the tool is not running is sent when it next is.** The tool is a lazy one, and runs while something holds it: an agent that declares it being in a run, a puppet among them, or a puppet's stream being open, as an eager puppet's always is. What it owes is in its database, and it looks there at every start.

The tool names the two puppets' images by digest: a puppet is made of
the image this release of the tool was built with, whatever has been
released since.

## A puppet

A puppet is an agent like any other to everything else in Diverge: it
is served tools, it is sent messages, and it is asked for decisions.
What it does with each is not its own to say.

- **It is made by the tool.** Its template's arguments name the
  Puppeteer tool it belongs to, and the other tools it depends on. It
  declares them all at its registration, and asks the daemon for one
  thing: that tool's API.
- **It opens a stream to the tool**: a WebSocket on the tool's API.
- **What it is handed, it tells the tool**: a chat's messages, every
  message that arrives while that run is open, a structured decision,
  a run of its own.
- **What the tool tells it, it does**: say a chunk in the open run,
  end the run, begin a run of its own, make an MCP exchange with the
  tools it is served, or end its program.
- **It says nothing of its own.** A run's stream carries the chunks
  the tool had it say and no other, not even the message it was
  handed said back, and the run stays open until the tool ends it.

| | eager | lazy |
|---|---|---|
| its container | kept running | run while something holds it |
| its stream to the tool | always | only while a run is open |
| MCP exchanges | at any time | during a run |
| a run of its own | when the tool says | never |

## The protocol

Every message is text: one JSON object with a `type`. It is stated in
full in [`protocol.rs`](Puppeteer-Agent-Library/src/protocol.rs).

What the puppet says:

| `type` | members | when |
|---|---|---|
| `hello` | `mode`; `run`: the open run in full, or `null` | first, on every connection |
| `run` | `id`, `request` | a run began |
| `enqueued` | `run`, `messages` | messages joined the open run |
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
released first, and the tool after them with their digests in it.

## License

[MIT](LICENSE), © Objective Artificial Intelligence, Inc.
