# Agent ergonomics

The tool already works. Now make it clear and cheap for coding agents to use. Do not add new features, remove capabilities, or fix logic bugs. Focus on what agents read and receive: MCP tool schemas, parameter descriptions, server instructions, prompts, error messages, and tool outputs.

Go through the principles below one at a time and judge the tool interface by each one on its own terms. Go after the highest-impact changes first.

At its biggest, one change makes a big improvement on several principles at once. A big improvement on only one principle is a step below that. A small improvement on one principle is a sliver. So are many small improvements spread across several.

## Clarity over exhaustive accuracy

Aim for clarity, not edge-case coverage. Orient a capable agent with clear boundaries and concrete examples, then stop. Cut defensive bans, internal implementation details, leaked code documentation links, and caveats for hypothetical mistakes. State what a tool is for and when an agent must leave it alone, especially when internal callback tools sit next to user tools.

At its biggest, you rewrite dense, rule-heavy tool descriptions or prompts into short, clear framing with unmistakable boundaries between user tools and internal callbacks. Deleting one stale doc link or one extra warning is a sliver.

## Progressive disclosure

Make the common call obvious at a glance and move rare options behind config or a second read step. An agent should call the main tool with one or two arguments and let defaults handle the rest. When an agent needs current defaults or advanced options, give it a clean read path on demand instead of sending everything up front.

At its biggest, you reshape a crowded tool or noisy output so the default call needs only the essentials and advanced detail loads on demand. Moving one optional flag out of a description is a sliver.

## Cheap to keep loaded

Every MCP tool definition sits in an agent's context window on turns that never call the tool. Keep the upfront schema small. Cut fields that belong in config files, drop repeated prose across sibling parameters, and do not explain concepts a capable model already knows. Every line in a schema must prevent a real mistake.

At its biggest, you cut thousands of schema bytes by moving rare overrides out of the main tool schema, collapsing redundant definitions, and cutting filler descriptions across every tool. Trimming a few words from one parameter description is a sliver.

## Actionable errors

An error message is an instruction to an agent that just hit a wall. State what failed, why it failed, and the exact next move to fix it, including the concrete command, file path, or field name. Do not return a raw internal trace or a vague status when the tool knows how to recover.

At its biggest, you replace generic internal errors across auth, configuration, and validation with specific messages that tell the agent the exact recovery step. Improving one error string is a sliver.

## High-signal outputs

Return only the facts the calling agent needs to report to the user or take the next step. Cut internal bookkeeping fields, raw dumps, and boilerplate narration. Include concrete identifiers, links, and verdicts so the agent can answer follow-up questions without extra calls.

At its biggest, you reshape tool responses and status summaries so one call gives the agent the exact outcomes, verdicts, and links it needs while dropping noisy internal fields. Renaming or dropping one output field is a sliver.
