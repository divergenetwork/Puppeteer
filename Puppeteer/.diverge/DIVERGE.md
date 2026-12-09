---
{
  "type": "tool",
  "name": "puppeteer",
  "description": "Makes puppets: agents with no model that do nothing of their own, and only what the agent that made them has them do.",
  "schema": {
    "$schema": "https://json-schema.org/draft/2020-12/schema",
    "title": "Arguments",
    "description": "The arguments a tool of this image is made with: none. An agent\ndeclares the tool with `{}`.",
    "type": "object",
    "additionalProperties": false
  },
  "memory": 134217728,
  "disk": 268435456,
  "mode": "lazy",
  "scope": "template",
  "api": true
}
---
# Puppeteer

The tool an agent makes puppets with, and controls them through.
Source:
[github.com/divergenetwork/Puppeteer](https://github.com/divergenetwork/Puppeteer).

A **puppet** is an agent with no model. To everything else on the
daemon it is an agent like any other: it is served tools, it is sent
messages, and it is asked for decisions. What it does with each is not
its own to say: it does only what the agent that made it has it do.

There are two, and a puppet is one or the other from the start:

| | [eager](https://diverge.network/registry/diverge/puppeteer-agent-eager) | [lazy](https://diverge.network/registry/diverge/puppeteer-agent-lazy) |
|---|---|---|
| its container | kept running | run while something holds it |
| reached | at any time | during a run |
| a run of its own | when it is told to | never |

## Declaring it

An agent declares this tool among its dependencies, with no arguments
and nothing beyond its image:

```json
{ "image": { "digest": "sha256:…", "references": [{ "registry": "registry.diverge.network", "name": "diverge/puppeteer" }] }, "extra_memory": 0, "extra_disk": 0, "arguments": {} }
```

It is one tool for every agent that declares it so, and each agent has
its own puppets there: no agent lists, or deletes, another's.

It makes a puppet only where it was declared exactly so. A puppet is
told which tool it belongs to, and a registration tells this tool only
its image and its arguments: one declared with extra memory, extra
disk, a mount or an exposure cannot say which tool it is.

## Tools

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

- **A puppet has no name.** It is known as the daemon knows it: by its
  template's id and its index among the agents of that template. Two
  puppets made with the same mode, dependencies and extras are of one
  template; made with any of them different, they are of two, and
  each template counts from 0.
- **A puppet's dependencies** are the tools it depends on, each a
  dependency template. The daemon deploys them for the puppet and
  serves them to it. Two puppets made with the same mode, dependencies
  and extras are agents of one template.
- **A puppet has 128 MiB of memory and 256 MiB of disk**, and what is
  asked for beyond them.
- **The puppet itself makes each MCP exchange**, when this tool tells
  it to over its stream, so what is asked sees the puppet as its
  caller. Several are made at once.
- **A puppet is reached only while its stream is open.** An eager
  puppet's always is. A lazy puppet's is only while it is in a run.
- **`call_tool` is made only in a run**, of either puppet: a puppet in
  none is its error. The call is said in the run as it is made, and
  the tool's response when it comes, so both are in the puppet's log
  as any agent's tool call is.
- **A list that changes is not told.** It is asked for again.
- **Every `send_` tool says one chunk in the run the puppet is in.**
  A puppet in no run is its error, and nothing is said. None of them
  ends the run.
- **`send_structured_decision` is said only as the answer to one.**
  The puppet's run is one it was handed a structured decision for,
  the answers are held to that decision's questions, and they are said
  once. Anything else is its error, and nothing is said.
- **A run stays open until `end_run` ends it.** A puppet ends none
  itself.
- **Only an eager puppet begins a run of its own, and only from no
  run.** `start_autonomous_run` answers when the puppet is in that
  run, with no time limit, and is an error where another run began
  first.
- **`kill_puppet` ends a puppet's program, and deletes nothing.** The
  daemon takes it as any agent whose container exited on its own: an
  eager puppet is started again, and a lazy one is down until it is
  next handed something. A puppet in a run is killed only with a
  notification, which it says in that run as a fatal one; a puppet in
  no run, only with none. Anything else is its error, and the puppet
  lives.
- **A puppet is deleted only while it is in no run.** An eager puppet
  is deleted as a lazy one is: the daemon keeps it running no longer,
  and stops it. Its queue is deleted with it.

## What a puppet is handed

Everything a puppet is handed is kept in its queue: each message of a
chat, each message that joins a run, and each structured decision. The
agent the puppet is of reads it with `read_messages`.

- **A queue is read first in, first out, and each thing once.**
  `count` is how many are read at most, 1 where absent. It is read
  whether or not the puppet is reached.
- **A puppet says a thing back as it is read**, where it is still in
  the run the thing came in, and not before. That is where the
  puppet's log has what it was handed, and what whoever sent it and
  watches is answered with first. What came in a run that is over is
  read all the same, and said back nowhere.
- **What is not read stays**, whatever becomes of its run, until it is
  read or its puppet is deleted.

The agent is told that a queue holds something by a message, exactly
this and nothing else, with one line for each of its puppets that has
something new:

```text
<Puppeteer>
Puppet {template}.{index} has {n} messages in its queue
</Puppeteer>
```

- **At most one such message every 60 seconds.** The first thing to
  come when none was sent in that time is told at once. Whatever comes
  before the time is up is told in one message, when it is up.
- **Everything that comes is told of.** `{n}` is everything that
  puppet's queue holds then.
- **`mute` holds the messages back**, for up to 24 hours from when it
  is asked. What came meanwhile is told in one message when the mute
  ends, or at `unmute`. A mute asked for during a mute takes its
  place. A mute holds nothing back from a queue, and nothing from
  being read.
- **A message that falls due while the tool is not running is sent
  when it next is.** The tool is a lazy one, and runs while something
  holds it: an agent that declares it being in a run, a puppet among
  them, or a puppet's stream being open, as an eager puppet's always
  is. What it owes is in its database, and it looks there at every
  start.

## What it keeps

In its own database: whose each puppet is, the agent that made it, its
template and its index, and what it was made with; each puppet's
queue; and, for each agent, when it was last told of its queues and
until when it is muted. Which run a puppet is in it has from the
puppet's stream, and keeps only while that is open.

## What it needs

128 MiB of memory and 256 MiB of disk. It asks the daemon for leave to make an agent template and an agent, to
tag an agent that has never run with its own tag, to read and delete
the agents that carry that tag, the puppets it made and no other
agent, and to send a message to the agents that declare it.
