---
{
  "type": "tool",
  "name": "puppeteer",
  "description": "Makes puppets: agents with no model that do nothing of their own, and only what the agent that made them has them do.",
  "schema": {
    "$schema": "https://json-schema.org/draft/2020-12/schema",
    "title": "Arguments",
    "description": "Which tools this Puppeteer may give its puppets.",
    "type": "object",
    "properties": {
      "tools": {
        "description": "The tool templates this Puppeteer may put on a puppet, and take\noff one: `\"none\"`, `\"any\"`, the ones listed, as\n`{\"ids\": [\"<tool template id>\"]}`, or the ones tagged, as\n`{\"all_tags\": [\"…\"]}` or `{\"any_tags\": [\"…\"]}`. Required:\nnothing is allowed by leaving it out.",
        "$ref": "#/$defs/Allowed"
      }
    },
    "additionalProperties": false,
    "required": [
      "tools"
    ],
    "$defs": {
      "Allowed": {
        "description": "How far over tool templates a Puppeteer reaches: none of them, all\nof them, the ones listed, or the ones the tags let through.",
        "anyOf": [
          {
            "description": "`\"none\"` or `\"any\"`.",
            "$ref": "#/$defs/Word"
          },
          {
            "description": "Exactly the tool templates listed, each by its id.",
            "$ref": "#/$defs/ToolsTemplatesListed"
          },
          {
            "description": "The tool templates that carry every one of `all_tags` and any\none of `any_tags`.",
            "$ref": "#/$defs/Tags"
          }
        ]
      },
      "Word": {
        "description": "One of the two words.",
        "oneOf": [
          {
            "description": "No tool template: a puppet is given no tool.",
            "type": "string",
            "const": "none"
          },
          {
            "description": "Every tool template there is.",
            "type": "string",
            "const": "any"
          }
        ]
      },
      "ToolsTemplatesListed": {
        "description": "Exactly the tool templates listed, as a grant's `within` names them: the\nobject `{\"ids\":[…]}`, one member and no other, so that it\ndecodes as neither the word `\"any\"` nor a tags test. Each is a template by its id.\nIt reaches those and no other, whatever their tags, judged at every\nrequest; one that does not exist, or no longer does, is reached by\nnothing. An empty list reaches nothing. See\n[`Reach`](crate::shared::permission::Reach).",
        "type": "object",
        "properties": {
          "ids": {
            "description": "The tool templates reached.",
            "type": "array",
            "items": {
              "type": "string"
            }
          }
        },
        "additionalProperties": false,
        "required": [
          "ids"
        ]
      },
      "Tags": {
        "description": "Which of a kind a grant reaches, by their tags: those carrying\nevery one of `all_tags` and any one of `any_tags`. A member that\nis empty is absent, and passes everything; both empty is every one\nof the kind, which `\"any\"` says more plainly. Read as a TEST, as\nthe civilization reads a `within`: a thing passes when it passes every\nmember given. The two words are the ones every list filter of the\ncivilization's already has, so a grant here and a grant of the civilization's\nread tags the same way. No other member decodes: a `within` that\nnamed something beside its tags would otherwise read as no tags at\nall, which is everything, and a grant must never widen by being\nmisread. Naming records is the other form of a\n[`Reach`](super::Reach), and is never written with this one.",
        "type": "object",
        "properties": {
          "all_tags": {
            "description": "Every one of these among the thing's tags. Absent when empty,\nand then any tags.",
            "type": "array",
            "items": {
              "type": "string"
            }
          },
          "any_tags": {
            "description": "Any one of these among the thing's tags; with `all_tags`, both\nhold. Absent when empty, and then any tags.",
            "type": "array",
            "items": {
              "type": "string"
            }
          }
        },
        "additionalProperties": false
      }
    }
  },
  "memory": 134217728,
  "disk": 268435456,
  "mode": "lazy",
  "scope": "template",
  "api": true
}
---
# Puppeteer

Lets an agent make **puppets** and control them. A puppet is an agent
with no model. To everything else on the civilization it is an agent like
any other: it has tools, it is sent messages, and it is asked for
decisions. It does only what the agent that made it has it do: say
this, call that tool, end the run.

An agent uses one to try a tool as an agent would, or to stand in for
an agent in a conversation.

## Setting it up

Make the tool's template, and give it to each agent that is to have
puppets:

```bash
diverge run tools templates create '{
  "image": {"digest": "sha256:<this image's digest>",
            "references": [{"registry": "registry.diverge.network", "name": "diverge/puppeteer"}]},
  "extra_memory": 0,
  "extra_disk": 0,
  "arguments": {"tools": "any"}
}'
# {"created":"<tool template id>"}
diverge run agents edit '{"agent":{"name":"<agent>"},"patch":[{"op":"add","path":"/tools/<tool template id>","value":{}}]}'
```

`tools` is the one argument, and it is required: which tools this
Puppeteer may give its puppets.

| `tools` | the Puppeteer may give a puppet |
|---|---|
| `"none"` | no tool |
| `"any"` | any tool template on the civilization |
| `{"ids": ["<tool template id>", …]}` | exactly the tool templates listed |
| `{"all_tags": ["…"]}`, `{"any_tags": ["…"]}`, or both | the tool templates that carry every one of `all_tags` and any one of `any_tags` |

- **Choose it with care.** A puppet calls its tools as itself, at its
  agent's word, so an agent with a Puppeteer can use every tool that
  Puppeteer may give. `diverge run tools templates tag` puts a tag on a
  tool template.
- **Add nothing else to the template.** A Puppeteer made with extra
  memory, extra disk, a mount or an exposure makes no puppet, and says
  so.
- **Agents given the same template share one Puppeteer**, and each has
  its own puppets there: no agent lists, controls or deletes
  another's.

## What an agent does with it

An agent sees each tool as `puppeteer_<name>`.

| tool | what it does |
|---|---|
| `create_puppet` | makes a puppet: `mode`, `eager` or `lazy`, and optionally `tools`, the ids of the tool templates it is given, `extra_memory` and `extra_disk` |
| `list_puppets` | the agent's puppets: each one's tools, whether it is running, whether it is in a run and of what kind, and how much waits in its queue |
| `get_puppet_arguments` | what a puppet's template was made with |
| `add_tool` | gives a puppet a tool, by the tool template's id |
| `remove_tool` | takes a tool from a puppet |
| `delete_puppet` | deletes a puppet |
| `list_tools` | the tools a puppet has, as the puppet sees them |
| `call_tool` | has a puppet call one of them, in the run it is in |
| `list_resources` | the resources a puppet is served |
| `read_resource` | has a puppet read one of them |
| `send_text_content` | has a puppet say text, as its answer |
| `send_reasoning` | has a puppet say text, as its reasoning |
| `send_image_content` | has a puppet produce an image |
| `send_audio_content` | has a puppet produce audio |
| `send_refusal` | has a puppet say text, as a refusal |
| `send_structured_decision` | has a puppet answer a decision it was handed, by its `key`: a decision's run takes more decisions while it is open, and each is answered by its own |
| `send_notification` | has a puppet put a note in its run |
| `end_run` | ends the run a puppet is in |
| `start_autonomous_run` | has an eager puppet begin a run of its own |
| `kill_puppet` | ends a puppet's program, as a crash does |
| `read_messages` | reads what a puppet was handed, from its queue |
| `mute` | holds back the messages that tell the agent of its queues, for up to 24 hours |
| `unmute` | ends that mute |

Only an agent can call them: a puppet is the agent's that made it.

## What to know

- **There are two kinds of puppet**, chosen when one is made:

  | | eager | lazy |
  |---|---|---|
  | its container | kept running | runs while something holds it |
  | can be had to call a tool | in a run | in a run |
  | can begin a run of its own | yes | no |

- **A puppet takes 128 MiB of memory and 256 MiB of disk** on your
  provider, and what was asked for beyond them. An eager one takes
  them for as long as it exists.
- **A puppet shows on the civilization as an agent** named
  `puppet-eager-…` or `puppet-lazy-…`, tagged `puppeteer-…`. Its log
  has what it was made to say and call.
- **A puppet's tools can be changed at any time**, in a run or out of
  one, with `add_tool` and `remove_tool`. A tool the puppet is in the
  middle of calling is not taken until the call is answered.
- **A tool template must exist before it is given.** The Puppeteer
  makes none: make it with `diverge run tools templates create`.
- **What a puppet is handed waits in its queue** until its agent reads
  it: each chat message and each structured decision. The agent is
  told by a chat message, exactly this, with a line for each puppet
  that has something new, at most once every 60 seconds:

  ```text
  <Puppeteer>
  Puppet {template}.{index} has {n} messages in its queue
  </Puppeteer>
  ```

- **A puppet's run stays open until its agent ends it.** Whoever
  messaged the puppet waits that long.
- **A puppet outlives the agent that made it**, unless that agent
  deletes it. A puppet is deleted only while it is in no run.

## What it is allowed to do

- **Make agent templates and agents**: its puppets.
- **Tag an agent that has never run** with its own tag, and **read
  and delete the agents that carry that tag**: its puppets, and no
  other agent.
- **Message the agents that have it**: the message above.
- **Give tools to its puppets, and take them**: the tool templates
  `tools` allows, and no other. With `"none"` it does not ask for
  this at all.

## What it keeps

Whose each puppet is, what each puppet was handed and has not been
read, and each agent's mute, until the Puppeteer's template is
deleted. A puppet's queue goes when the puppet is deleted.

## If it does not work

| what the agent is told | why | what to do |
|---|---|---|
| "this Puppeteer tool is not allowed that tool template" | `tools` does not reach it | Give the agent a Puppeteer whose `tools` does |
| "the civilization has no tool template of that id" | The tool template was never made, or the id is another civilization's | Make it, and give its id |
| "this Puppeteer tool's template has extra memory, extra disk, a mount or an exposure" | The template was not made plain | Make it again as above, with nothing added |
| "a puppet is an agent's … the caller is no agent" | A person, or a tool, called it | Have the agent call it |
| "the puppet … is in a run, and a puppet is deleted only while it is in none" | Its run is open | `end_run`, then delete |

Source: [github.com/divergenetwork/Puppeteer](https://github.com/divergenetwork/Puppeteer).
