# Tokhog

Counts the tokens your AI coding tools used and estimates what they would cost
at list prices, by day, month, model, session or tool. It reads the logs those
tools already keep on your computer. Nothing is sent anywhere, and there is no
telemetry. Windows and macOS.

## Run it

    tokhog                      # the last 30 days with usage; --all for every day
    tokhog models               # also: monthly, sessions, tools
    tokhog --since 2026-12-01 --tool claude,codex
    tokhog tools --json
    tokhog --exact              # 1,234,567 instead of 1.2M
    tokhog projects             # by project folder
    tokhog providers            # OpenCode split by whose service answered
    tokhog limits --ask         # how much of your plans is used
    tokhog sources              # where it looks and what it found
    tokhog update               # get the latest release; --check only looks
    tokhog changelog            # what changed in each version

On Windows, double-click `tokhog.exe`, or run `.\tokhog.exe` in a terminal
in its folder. The file is not signed, so Windows may warn you first.

The first run reads all logs, which can take minutes if there are many. It
shows how far it is and saves now and then, so a run you stop with Ctrl+C is
not lost. `--tool claude` reads only that tool.

To build it yourself, install Rust 1.89 or newer (https://rustup.rs), then:

    cargo test --workspace
    cargo build --release -p tokhog     # target/release/tokhog

## What it can count

Claude Code, Codex, OpenCode and Antigravity have been run on one person's real
logs. The other readers were tested on made-up sample logs only.

| Counted from files on your computer | Limits |
| --- | --- |
| Claude Code, Codex, OpenCode, Gemini CLI, OpenClaw, Kimi (CLI, Code, Work), Command Code, MiMo Code and Desktop, Muse Code, ZCode, DeepSeek Harness, MiniMax Code, Qwen Code, Cline, Pi | |
| GitHub Copilot | Only the command line tool, not the editor extensions |
| Grok Build | Only the command line tool |
| Hermes Agent, Mistral Vibe | One total per session, counted on the day it started. Hermes also tells how many requests it made |
| Antigravity | Only newer `.db` files; the older ones are encrypted |
| LM Studio | Only requests to its local server, not chats in the app; costs nothing |

Folders added under More folders in the window's Settings are read too, by both
programs. They are kept in `folders.txt` beside Tokhog's other data, one
`tool=folder` on each line, with a `-` in front for those taken out again.
`tokhog sources` lists them.

**Needs a file or a key:** Cursor and the Grok Build desktop app, see below.

**Not built yet, but the service has an official usage API:** OpenRouter,
Alibaba Cloud Model Studio and Ollama's cloud. Models used from these services,
or from StepFun, GLM, DeepSeek or MiniMax, inside a tool listed above are
counted already.

**Cannot be counted:** Grok Bot (keeps no counts on the computer), Manus and
Notion AI (report credits, not tokens), local Ollama (does not save its
counts), and chat websites.

## Plan limits

`tokhog limits` shows how much of the 5-hour, weekly and monthly limits is
used, when they reset, and when they run out at the current pace. Codex writes
its limits into its logs, so that part works offline. `--ask` gets newer ones,
and those of tools that write none. It goes online:

- It starts your own installed Codex (`codex app-server`) and Claude Code
  (`claude -p "/usage"`), which ask with the sign-in they have. No model is used,
  and tokhog does not see the sign-in. Claude Code needs one of its own, even
  if you use the desktop app: run `claude auth login` once.
- For OpenCode Go it asks `opencode.ai` with a key you stored with
  `tokhog opencode-key store`. Without a key it asks nothing.

Command Code shows its limits only in its own chat. `--command-code goat` (or
another plan) estimates the 5-hour and weekly ones from your logs, OpenCode with
Command Code's models included. It works offline. Use on other computers, deals
on single models and a window begun before the logs start make it wrong.

## Cursor (optional)

Cursor keeps its numbers online. Pick one:

- Export the usage file (CSV) from Cursor's dashboard, then run
  `tokhog cursor import FILE`. This stays offline.
- For teams: `tokhog cursor connect` stores an Admin API key in Windows
  Credential Manager or the macOS Keychain, and `tokhog cursor sync` fetches
  the team's usage. `--email`
  gets one member's instead, and keeps it apart from the team's. `tokhog cursor disconnect` removes the key and
  the usage kept here.

The team key was tested only against a pretend server.

## How the cost is worked out

The price list is built in (LiteLLM's list plus vendors' price pages, read on
2026-12-24). Subscriptions are not taken into account: the cost is what the
same tokens would cost through the API. If a model is not in the list, the cost
the tool wrote down is used; if there is none, or it is 0, its tokens are shown
as unpriced. Models that OpenCode offers with `-free` in their name count as $0.
Names that only add how hard to think, such as `-high` or `-tiered`, get the
price of the plain model, which is an assumption. `tools/update_prices.py` rebuilds the list.

Tools delete old logs. What Tokhog read from a log before that stays in the
totals, in `kept.bin` beside its other data. `tokhog forget-deleted` tells how
much that is, and with `--yes` stops counting it. A log that was only moved
counts once.

Files that did not change are not read again. From log files that only grow just
the new lines are read, and from OpenCode's database just the newest rows.

## Speed

Measured on 2026-12-24 on a 4-core Linux machine, with 762 MB of generated
Claude Code and Codex logs (2,000 sessions, 120,000 requests) that the system
already held in memory. Windows and macOS were not measured. All three programs
counted the same totals.

| | Time | Peak memory |
| --- | --- | --- |
| tokhog, reading everything | 0.3 s | 17 MB |
| tokhog, later runs | 0.04 s | 16 MB |
| ccusage 20.1.4, every run | 0.2 s | 92 MB |
| tokscale 4.27.2, first run (one measurement) | 1.7 s | 175 MB |
| tokscale 4.27.2, later runs | 0.4 s | 126 MB |

ccusage is a little faster on a full read. Kept open with one new line every
two seconds, tokhog's library used 0.2% of one core and 19 MB. To repeat it:

    cargo run --release -p tokhog-bench -- generate FOLDER 2000
    cargo run --release -p tokhog-bench -- watch FOLDER 20

## Parts

- `crates/core`: the library. `live::Live` is the interface for a window.
- `crates/cursor`: Cursor import and sync. Goes online.
- `crates/ask`: plan limits that no log has. Goes online, or has the tools do so.
- `crates/update`: finds, checks and installs releases. Goes online.
- `crates/cli`: the `tokhog` command.
- `crates/bench`: makes sample logs and measures.

MIT licensed, see `LICENSE`. `notices.sh` collects the licences of the libraries. `THIRD_PARTY.md` has the notice for the prices.

Tool names belong to their owners. Tokhog is an independent project, not
affiliated with or endorsed by them.
