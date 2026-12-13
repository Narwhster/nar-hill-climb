# Onboarding and docs

The tool already works. Now make it effortless for a new user or a coding agent to install, configure, and run it for the first time. Do not add new features or change core behavior. Focus on what a first-time user reads: the README, example config, CLI help text, and setup command output.

Go through the principles below one at a time and judge the documentation and setup output by each one on its own terms. Go after the highest-impact changes first.

At its biggest, one change makes a big improvement on several principles at once. A big improvement on only one principle is a step below that. A small improvement on one principle is a sliver. So are many small improvements spread across several.

## Five minutes to a real run

Show what the tool does in two sentences, list its prerequisites, and walk straight from install to a working first run. Put the common path at the top. Move rare options, deep configuration, and internal design notes below it.

At its biggest, you reorganize a scattered README or setup flow into one direct path from install to a working first run with every prerequisite stated up front. Reordering one heading or shortening one intro sentence is a sliver.

## Clarity over exhaustive accuracy

Aim for a clear picture, not an exhaustive manual. Explain the main workflow and the common case cleanly, then stop. Do not bury a first-time reader under every rare flag, platform footnote, or edge-case caveat just to be technically complete. Point to `--help` or a reference section for details that only matter later.

At its biggest, you cut walls of edge-case caveats, rare option tables, and minor footnotes out of the main guide so the core setup and workflow read cleanly in one pass. Deleting one footnote or minor caveat is a sliver.

## Works for humans and coding agents

A person skimming the README and a coding agent told to install and set up the repository both need exact commands, exact file paths per OS, and a working copy-paste config. Never leave a setup step implied, such as "configure your client" or "authenticate first", when one concrete command or snippet removes the guesswork.

At its biggest, you replace vague setup prose with exact install commands, client registration snippets, OS config paths, and a complete starter config that both a human and an agent can follow without reading source code. Adding one missing flag to a command example is a sliver.

## Zero hidden gotchas

Document every step where a new user is likely to stall: approval screens, required permission levels, OS-specific paths, and what the tool changes on disk or in the repository. Put the hint at the exact moment the user hits that step, in both the CLI output and the docs.

At its biggest, you call out every real setup trap across login output, diagnostic checks, and README steps so a first-time user never has to guess what a screen or error expects. Adding one small tip is a sliver.

## Matches reality

Every command, flag, config key, file path, and default in the README, example config, and CLI help must match what the binary actually accepts and runs. Remove stale examples, dead flags, and contradictions between docs and code.

At its biggest, you align every command, default value, config key, and path across the README, example config, and CLI help with the real binary. Fixing one typo in a flag name is a sliver.

## Plain, scannable writing

Write short, direct sentences in active voice. Say what each command or setting does with concrete names and numbers instead of vague claims. Use one name per concept, cut filler phrases, and delete any sentence that could appear unchanged in another project's README.

At its biggest, you cut filler sections, marketing language, and repetitive prose across the README, example config, and CLI help so every line carries a real fact. Tightening one sentence is a sliver.
