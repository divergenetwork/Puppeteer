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
| `create_puppet` | makes a puppet for the calling agent: `mode` (`eager` or `lazy`), and optionally `dependencies`, `extra_memory`, `extra_disk`. It answers the puppet's `index` |
| `list_puppets` | the calling agent's puppets, with whether each is running and whether it is in a run |
| `delete_puppet` | deletes one, by its `mode` and `index` |

- **A puppet has no name.** It is known by its mode and its index:
  each agent's eager puppets are numbered from 0 as they are made, and
  its lazy ones are too, and an index is never used again. That index
  is this tool's. The number the daemon gives a puppet is another: it
  counts the agents of one template, and puppets made with different
  dependencies or extras are of different templates.
- **A puppet's dependencies** are the tools it depends on, each a
  dependency template. The daemon deploys them for the puppet and
  serves them to it. Two puppets made with the same mode, dependencies
  and extras are agents of one template.
- **A puppet has 128 MiB of memory and 256 MiB of disk**, and what is
  asked for beyond them.
- **A puppet is deleted only while it is in no run.** An eager puppet
  is deleted as a lazy one is: the daemon keeps it running no longer,
  and stops it.

## What it keeps

Whose each puppet is, in its own database: the agent that made it, its
mode and its index, and where the daemon has it.

## What it needs

128 MiB of memory and 256 MiB of disk. It asks the daemon for leave to
make an agent template and an agent, to tag an agent that has never
run with its own tag, and to read and delete the agents that carry
that tag: the puppets it made, and no other agent.
