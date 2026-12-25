# Contributing to Tokhog

Thank you for helping. Small fixes can go straight into a pull request. For anything larger, please open an issue first, so that nobody builds something we cannot take.

## Never post real logs or keys

Logs of AI tools hold your conversations, file paths and sometimes passwords. Do not put them in issues, pull requests or tests, not even shortened. Write a small made-up sample with the same structure instead. If you posted a key by accident, revoke it at once, because deleting the post is not enough.

## Our rules

- **Stay light.** Tokhog runs all day. Watch memory, processor use and disk writes, and mention it if your change affects them.
- **No tracking.** No telemetry, no analytics, no crash reports sent anywhere.
- **Offline by default.** Anything that goes online is off until the person turns it on, and says plainly whom it contacts.
- **Respect sign-ins.** Never read another tool's stored sign-in, and use only documented ways to ask a service.
- **Few libraries.** Add one only if it is well known, maintained and really needed. It must come from crates.io with a licence listed in `window/deny.toml`.
- **No company logos.** See [Pictures](#pictures).
- **Original work.** Do not copy code from other token counters. By sending a contribution you agree that it is released under the [MIT license](LICENSE).
- **Honest numbers.** If something is an estimate or a guess, the window says so.

You may use AI tools to write code. You are still responsible for it, so read it, test it and be ready to explain it.

## Build and test

You need [Rust](https://rustup.rs) 1.95 or newer. The command alone also builds with 1.89. The two folders must stay next to each other:

- `tokhog/` holds the counting library, the command line version and everything that goes online.
- `window/` holds the desktop window.

```
cd tokhog
cargo test --workspace
cargo run -p tokhog -- tools

cd ../window
cargo test
cargo run -- --sample
```

`--sample` fills the window with made-up numbers. Please use it for screenshots. Quit a Tokhog that is already running first, because only one copy runs at a time.

A build for daily use is `cargo build --release` in `window/`, or `cargo build --release -p tokhog` in `tokhog/`.

On Linux the window needs X11 and the library `libxkbcommon-x11`. The desktop pet and the tray icon do not exist there.

If you added or updated a library, also run these:

```
cargo install cargo-audit cargo-deny
cd tokhog && cargo audit
cd ../window && cargo deny check
```

To try it with many logs, make some up in an empty folder:

```
cd tokhog
cargo run --release -p tokhog-bench -- generate FOLDER 2000
```

## Add a tool

A tool can be added if it keeps token counts in files on the computer, or if its service has a documented way to ask for them. Open an issue first and say where its logs are.

In `tokhog/crates/core`:

1. Add `src/sources/<tool>.rs`. `qwen.rs` is a short example for logs with one JSON value per line, `vibe.rs` for whole JSON files and `hermes.rs` for databases. Begin the file with a comment that says where the logs are.
2. Add the tool to `src/sources/mod.rs`: the module, the `Tool` list with `ALL`, `key`, `title`, `roots`, `format` and `filter`, and then `line`, `whole` or `database`, whichever reads it. The compiler points out most places you missed.
3. Raise the number in `VERSION` in `src/cache.rs`, so that nobody keeps old results. Do this whenever a reader changes.
4. Add a test with a made-up log to `tests/tools.rs`. Cover what makes this tool tricky, such as retries, copied sessions, or cache tokens that are already part of the input.
5. If its models have no price yet, see [Prices](#prices).

Then in `window/`, add the tool's hog to `tools!` in `src/hogs.rs`, before the last entry. Its title must be the same as in `Tool::title`. Without a hog of its own, a tool gets the plain one, and that is fine for a first version.

Finally, add the tool to the tables in both `README.md` and `tokhog/README.md`. Say what is not counted, and whether you tried it on real logs.

## Prices

`tokhog/crates/core/data/prices.tsv` is made by `tokhog/tools/update_prices.py`, so do not edit it by hand. The script starts from LiteLLM's list. Prices that are missing there go into `EXTRA` in the script, with a comment that names the company's own price page and the date you read it.

## Pictures

Every tool has a hog with a costume that plays on the tool's name. The hogs were made with OpenAI's Codex and its image generation. We never use company logos or mascots, and nothing that could be mistaken for one, because those belong to their owners.

How to make a matching hog, including the text we used, is in [docs/making-hogs.md](docs/making-hogs.md). Say in your pull request how you made a picture. Only send pictures that you are allowed to release under the MIT license.

## Pull requests

- Keep each one to a single change, and say what it does and how you tested it.
- Name the systems you tried it on. We have no Mac, so results from one are very useful.
- Add a screenshot made with `--sample` if the window looks different.
- Do not change version numbers or the changelog. That happens with a release.
- Write texts in the window in plain, short English.

Please be kind to each other. The [code of conduct](CODE_OF_CONDUCT.md) applies everywhere in this project.
