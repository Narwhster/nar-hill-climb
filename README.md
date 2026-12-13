# nar-hill-climb

Point a group of coding agents at a codebase and give them **principles** that describe what better looks like.

1. **Climbers** work independently from the same starting point. They make as many meaningful improvements as they can, one commit per change. They stack changes only when one depends on another.
2. **Comparers** see each change alongside its parent, with no indication of which came first. They use your principles to decide which version is better and by how much.
3. **A change survives** if a majority of comparers see more than a sliver of improvement. Otherwise we discard it and everything that depends on it.

We merge the winning changes and repeat. By default, the climb stops when fewer than half the changes pass, the climbers propose nothing, or we finish five rounds.

## Get started

Ask your [T3 Code](https://github.com/pingdotgg/t3code) agent to handle [setup](#manual-setup).

> Set up https://github.com/narwhster/nar-hill-climb in my T3 Code.

When the browser asks, choose **Full access**. This lets workers edit files and run commands on your machine.

Open the project you want to improve in T3 Code and ask for your first climb.

> Run a hill climb on this repo with our code quality principles.

Your agent can find your principles and pick from your available models. One model is enough. If you don’t have principles yet, try the [code quality example](examples/principles/code-quality.md).

You can keep working or leave the conversation. The climb runs in separate threads and sends the result back to the conversation where you started it.

## Review a climb

Climbers start with your working copy, including uncommitted changes, unless you ask for a different starting revision. They work in temporary [Jujutsu](https://github.com/jj-vcs/jj) (`jj`) workspaces. In a plain Git repository, the first climb runs `jj git init --colocate` to add `.jj/` alongside `.git/`.

Your checkout stays where it was. If any changes survive, the climb leaves them on a new bookmark such as `hill-climb/9a12bc34`.

Worker threads are archived to keep your sidebar quiet. You can still ask your agent about them.

> What did we keep last time? Can you show me the comparison that rejected the parser change?

<details>
<summary>Review or stop a climb from the terminal</summary>

```sh
nar-hill-climb list --repo .
nar-hill-climb status <climb-id>
nar-hill-climb status <climb-id> --round 1   # Votes and thread links
nar-hill-climb status <climb-id> --json      # Full record
nar-hill-climb cancel <climb-id>             # Keep completed rounds
```

`status` prints the exact `jj diff` command for reviewing the result. To work on top of it, run `jj new <bookmark>`.

</details>

## Write your principles

A principle helps a comparer choose between two versions of your work. Describe a tradeoff you care about. Here’s one for a command-line tool.

> When a command fails, tell me what I can do next. If I misspell a setting, show me where you found it and the closest valid name. A longer message earns its space if it saves me a trip to the docs.

Save your principles in Markdown. For more examples, see [code quality](examples/principles/code-quality.md), [agent ergonomics](examples/principles/agent-ergonomics.md) and [onboarding](examples/principles/onboarding-docs.md).

## Choose how to climb

For a small change, try “Just do one round on the parser.” You can also describe exactly who should climb and who should compare.

> Have Neon and Astra climb and Opus judge both. Swap Astra and Opus in the next round. Keep alternating for up to seven rounds, with at most two workers at a time.

Save the parts you reuse. Run `nar-hill-climb init` to create a global config and see its location. For project defaults, put a `.nar-hill-climb.toml` in the repository root. Your request takes precedence over the project, and the project takes precedence over your global defaults.

<details>
<summary>Set up models and a rotation</summary>

Both config files use `[defaults]`. Replace the example path with one relative to your repository root or an absolute path. Your T3 Code agent can look up provider and model IDs with `orchestrator_capabilities`.

```toml
[defaults]
principles = ["examples/principles/code-quality.md"]
models = [
  { name = "neon", providerInstanceId = "antigravity", model = "gemini-4-neon" },
  { name = "astra", providerInstanceId = "codex", model = "gpt-6.3-astra" },
  { name = "opus", providerInstanceId = "claudeAgent", model = "claude-opus-5-5" },
]
```

By default, each model takes a turn climbing in list order. The next model from a different family compares. If all models share a family, the next model in the list compares. A single model gets a fresh thread for each comparison. Family defaults to the provider. Set `family` on a model if you group models differently.

To save the arrangement in the request above, add these lines under `[defaults]`.

```toml
rotation = [
  { climbers = ["neon", "astra"], comparers = ["opus"] },
  { climbers = ["neon", "opus"], comparers = ["astra"] },
]
max_rounds = 7
max_concurrency = 2
```

Round three uses the first entry again. Each name starts an independent worker, including repeats. For three votes on every eligible change, for example, use `comparers = ["neon", "astra", "astra"]`.

Use the model ID if you omit `name`. Lists replace earlier lists. Supplying new models clears the inherited rotation. Supplying just a rotation reuses your saved models.

Run `nar-hill-climb doctor --repo .` from the project root to check the result.

</details>

### Limits and stopping rules

Comparers rate the difference as `none`, `sliver`, `real_piece` or `most`. A vote counts toward keeping a change only if the comparer prefers it by at least a real piece. Ties go to the original.

| Setting | Default | What it controls |
| --- | --- | --- |
| `min_pass_ratio` | `0.5` | Continue if at least half the judged changes survive. Skipped dependents don't count. Use `0` to continue as long as anything survives. |
| `max_rounds` | `5` | Stop after this many rounds, even partway through a rotation. Use `0` for no round limit. |
| `max_concurrency` | `5` | Run up to this many workers at once per climb. The rest wait their turn. |

See the [example config](examples/config.toml) and [configuration reference](verification/CONFIGURATION.md) for provider options, installation settings and worked examples.

## Manual setup

You'll need T3 Code running locally with at least one model provider signed in, `jj` on your PATH, and a Git or jj repository you trust.

### 1. Install

**macOS and Linux**

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/narwhster/nar-hill-climb/releases/latest/download/nar-hill-climb-installer.sh | sh
```

**Windows PowerShell**

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/narwhster/nar-hill-climb/releases/latest/download/nar-hill-climb-installer.ps1 | iex"
```

The installers use `~/.cargo/bin` by default (`%USERPROFILE%\.cargo\bin` on Windows). The [release archives](https://github.com/narwhster/nar-hill-climb/releases) also include the example principles.

**Build from source with [Rust](https://rustup.rs/)**

```sh
git clone https://github.com/narwhster/nar-hill-climb.git
cd nar-hill-climb
cargo install --locked --path crates/nar-hill-climb
```

### 2. Connect T3 Code

Register `nar-hill-climb` as a **stdio MCP server for the whole T3 Code environment** so workers can reach it from their own workspaces. Use `nar-hill-climb` for both the name and the command, with no arguments. A T3 Code agent can register it with `t3_mcp_server_update` by omitting `projectId`.

If T3 Code can't find the command, use the full path from `command -v nar-hill-climb` or `where.exe nar-hill-climb` instead.

```sh
nar-hill-climb login
```

Get a sign-in code from **Settings → Sharing & access** in T3 Code or run `t3 auth pairing create`. In the browser, choose **Full access** so workers can edit files, run checks and use jj without pausing for approval.

Use `nar-hill-climb login --no-browser` to open the approval link yourself or `nar-hill-climb login --url <mcp-url>` for a different T3 Code endpoint.

### 3. Check the setup

```sh
nar-hill-climb doctor
```

This checks jj, the connection to T3 Code and the server registration. Saved defaults are optional. You're ready to [ask for a climb](#get-started).
