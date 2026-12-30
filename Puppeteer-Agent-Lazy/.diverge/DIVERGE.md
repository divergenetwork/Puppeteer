---
{
  "type": "agent",
  "name": "puppeteer-agent-lazy",
  "description": "A puppet, run when used: an agent with no model that does only what the Puppeteer tool tells it.",
  "schema": {
    "$schema": "https://json-schema.org/draft/2020-12/schema",
    "title": "Arguments",
    "description": "The Puppeteer tool the puppet belongs to. That tool writes this when\nit makes the puppet: nobody else has a reason to.",
    "type": "object",
    "properties": {
      "puppeteer": {
        "description": "The Puppeteer tool, by its tool template's id. The puppet does\nwhat that tool tells it, and nothing else.",
        "type": "string"
      }
    },
    "additionalProperties": false,
    "required": [
      "puppeteer"
    ]
  },
  "memory": 100663296,
  "disk": 268435456,
  "chat": {
    "prompt_modalities": {
      "image": true,
      "audio": true,
      "file": true
    }
  },
  "structured_decisions": {
    "prompt_modalities": {
      "image": true,
      "audio": true,
      "file": true
    },
    "instruction_modalities": {
      "image": true,
      "audio": true,
      "file": true
    },
    "choice_modalities": {
      "image": true,
      "audio": true,
      "file": true
    }
  },
  "mode": "lazy"
}
---
# Puppeteer agent, lazy

A puppet: an agent with no model, which does nothing of its own. It
does only what the agent that made it has it do: say this, call that
tool, end the run.

## You do not make one

The [Puppeteer](https://diverge.network/registry/diverge/puppeteer)
tool makes a puppet for an agent that asks it for one, and that agent
controls it through the tool. Give an agent the Puppeteer tool, as its
own page says, and it can make puppets.

It is **lazy**: its container runs while something holds it, as when
it is sent a message, and stops when its run has ended. It can be had
to call a tool only during a run, and begins no run of its own.

The other puppet is
[`puppeteer-agent-eager`](https://diverge.network/registry/diverge/puppeteer-agent-eager).

## What you see of one

- **An agent on your civilization** named `puppet-lazy-…`.
- **It is messaged like any agent.** It takes chat and structured
  decisions, with text, images, audio and files, and reads none of
  them: each waits for the agent that made it.
- **Its log has only what it was made to say and call.** It answers
  nothing by itself, and its run stays open until the agent that made
  it ends it.
- **Its tools are the ones the Puppeteer tool gives it**, and the
  Puppeteer tool itself.

## What the Puppeteer sets

The Puppeteer tool makes its template, and names itself in it three times:

- **`arguments`**: `puppeteer`, the Puppeteer's own tool template id.
- **`tools`**: the Puppeteer, so that the puppet always has it.
- **`authorizer`**: the Puppeteer, which decides what the puppet may do.

A puppet made any other way does nothing: the Puppeteer refuses one it did
not make.

## What it is allowed to do

One request: `tools/api`, to the Puppeteer that made it, which is how it is
told what to do. The Puppeteer refuses it any other. A tool given to it acts
under that tool's own `authorizer`.

## What it keeps

Nothing.

## Source

[github.com/divergenetwork/Puppeteer](https://github.com/divergenetwork/Puppeteer)
