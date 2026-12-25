![Tokhog: see what your AI coding tools eat, and what it costs.](docs/images/banner.png)

# Tokhog

Tokhog shows how many tokens your AI coding tools use, what that would cost at list prices, and how much of your plan is left. It is a small desktop window with a command line version beside it, written in Rust.

It reads the logs those tools already keep on your computer. You need no account, and it has no telemetry.

![The five skins of Tokhog with sample numbers](docs/images/skins.png)

*The five skins. All numbers and names in these pictures are made up.*

## What it does

- **Tokens and cost** for today, this month and all time, by tool, model and project.
- **Plan limits** for Claude Code, Codex and OpenCode Go, with a forecast of when you run out. For Command Code it can make an estimate.
- **Budgets and warnings**, for example when a session uses far more than you normally do.
- **Comparisons:** which tool has the most room left, whether your plans were worth it, and what this month would have cost on another model.
- **Private mode**, which hides money and project names.
- **A hog.** It grows as you use tokens, wins trophies, wears hats, races your tools against each other, and can walk above your taskbar.

![The Hog page, private mode and the More page with sample numbers](docs/images/pages.png)

<img src="docs/images/wrapped.png" width="560" alt="Tokhog Wrapped, a year on six cards, with sample numbers">

## Install

**Windows (64-bit)**

1. Make a folder for Tokhog, such as `Tokhog` in your user folder. Please do not run it straight from Downloads: Windows can load a harmful file lying next to a program together with it.
2. Download `tokhog-window-windows-x64.exe` from the [latest release](../../releases/latest) into that folder. For the command line version, take `tokhog-command-windows-x64.exe` and rename it to `tokhog.exe`.
3. Double-click it. The first start reads all your logs, which can take a while if you have many.

> [!NOTE]
> The Windows programs are **not signed** yet, so Windows or your antivirus may warn you. Only download Tokhog from this repository. If you would rather not trust a download, build it yourself.

**macOS (early version)**

GitHub builds Tokhog for Macs and tests it on an Intel Mac. One person has built it on a Mac with an Apple chip and says it opens and runs, but we have no Mac to try it on. If you use one, please [tell us how it went](../../issues/new/choose).

1. From the [latest release](../../releases/latest), download `tokhog-window-macos-arm64.zip` for a Mac with an Apple chip (M1 or later), or `tokhog-window-macos-x64.zip` for one with an Intel processor.
2. Unzip it and move Tokhog to your Applications folder.
3. Open it. It is not signed with Apple, so your Mac will refuse at first. Then open **System Settings**, **Privacy & Security**, and choose **Open Anyway**.

**Linux** is not a goal for now. The code builds there and its tests pass, which is handy for contributors.

**To remove Tokhog,** delete the program and the folder `%LOCALAPPDATA%\tokhog`. If you stored a key, first run `tokhog opencode-key forget` and `tokhog cursor disconnect` with the command line version.

## Supported tools

Tokhog has been run on real logs from Claude Code, Codex, OpenCode and Antigravity, all from one person. The other readers have only been tested on sample logs that we wrote ourselves. If a number looks wrong, please open an issue.

| Tool | What is counted |
| --- | --- |
| Claude Code, Codex, OpenCode, Gemini CLI, OpenClaw, Kimi (CLI, Code and Work), Command Code, MiMo Code, Muse Code, ZCode, DeepSeek Harness, MiniMax Code, Qwen Code, Cline, Pi | Everything in their logs |
| GitHub Copilot, Grok Build | Only their command line tools |
| Hermes Agent, Mistral Vibe | One total per session, on the day it started |
| Antigravity | Only its newer `.db` files, because the older ones are encrypted |
| LM Studio | Only requests to its local server, not chats in the app |
| Cursor | Only what you import or fetch, see below |

**Logs in another place?** Under More folders in Settings you can add folders, for example of a second profile. Settings also tells for each tool whether its logs were found.

**Cursor** keeps its numbers online. You can export the usage file (CSV) from its dashboard and import it in Settings. Teams can store an Admin API key with `tokhog cursor connect` instead.

**Not possible today:** Manus and Notion AI report credits instead of tokens, local Ollama and Grok Bot keep no counts, and chat websites leave no logs.

## Privacy

**What it reads.** Tokhog opens the log files and databases of the tools above, and never changes them. Those logs also hold your conversations. Tokhog takes only the counts and details such as time, model, session and project folder.

**What it saves.** Everything stays in `%LOCALAPPDATA%\tokhog` on your computer: your settings, and totals with model names, session ids and file and folder paths. It never saves message text. Keys you enter go into Windows Credential Manager or the macOS Keychain.

**When it goes online.** Only for these, and all of them are off until you choose them:

| What | Who is contacted | When |
| --- | --- | --- |
| Look for a new version | GitHub | At the start and once a day if you said yes, or when you ask. It installs only after you click |
| Claude and Codex limits | Anthropic and OpenAI, through your own installed Claude Code or Codex | Every 5 minutes while you use your tools, otherwise every 30 |
| OpenCode Go limits | opencode.ai, with a key you stored | The same |
| Cursor team usage | api.cursor.com, with a key you stored | Only when you run `tokhog cursor sync` |

Checking limits uses no tokens, and Tokhog never sees your Claude or Codex sign-in. Pictures and README badges are made on your computer and go nowhere unless you share them.

## Costs are estimates

The amounts are what the same tokens would cost through each company's API. They are not your bill, and they leave out subscriptions and discounts. The price list is built in and was last updated on 24 December 2026. A model that is missing from it uses the cost its tool wrote down, or is shown without a price.

## Command line

```
tokhog                      # the last 30 days with usage
tokhog models               # also: monthly, sessions, tools, projects
tokhog --since 2026-12-01 --tool claude,codex
tokhog limits --ask         # plan limits; --ask goes online
tokhog tools --json         # for scripts
tokhog --help               # everything else
```

More about the command, its prices and its speed is in [tokhog/README.md](tokhog/README.md).

## Not tested yet

- A real Mac, and the version for Apple chips on any Mac.
- Updating from a real GitHub release. So far updates have only run against a pretend one.
- OpenCode Go and Cursor team keys from real accounts.
- Claude limits from a signed-in account.

## Contributing

Bug reports, corrected prices and new tools are welcome. Please read [CONTRIBUTING.md](CONTRIBUTING.md) first, and **never post real logs or keys**. Report security problems [in private](SECURITY.md). What changed in each version is in the [changelog](tokhog/crates/update/CHANGELOG.md).

## Thanks

- [Token Monitor](https://github.com/Javis603/token-monitor) by Javis603 gave us the idea. Tokhog is written from scratch and shares no code with it.
- [LiteLLM](https://github.com/BerriAI/litellm) publishes the price list that ours is built from.
- [egui](https://github.com/emilk/egui) and many other Rust libraries do the heavy lifting. Their licences come with every release.

## License

[MIT](LICENSE). Tokhog is free and open source.

Tool names belong to their owners. Tokhog is an independent project, not affiliated with or endorsed by any of these companies. Its pictures are its own and use no company logos.
