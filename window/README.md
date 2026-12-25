# Tokhog window

A small window with the tokens and estimated cost of your AI coding tools: today,
this month and all time. It reads the logs on your computer through
`tokhog-core` and updates when they change.

It goes online only for plan limits that you turn on in Settings: it then starts
your own Claude Code or Codex, or asks OpenCode with a key you gave it, every 5
minutes while you use a tool and otherwise every 30 (`src/asker.rs`). This uses no
tokens.

- The icon by the clock shows the most used limit in percent, red when it runs out
  before it resets.
- Close hides the window; the tray icon brings it back. Quit is in Settings and
  in the tray menu.
- Five skins (Headline, Receipt, Tiles, Board, Classic), each light and dark. They
  are in `src/skins.rs`, the "More" page, the week and the mini window in `src/more.rs`; the "Hog" page in `src/pen.rs`, `src/life.rs` and `src/trophies.rs`, and Tokhog Wrapped in `src/wrapped.rs`; what the hog
can wear in `src/outfit.rs`, the desktop pet in `src/pet.rs` and `src/pet_window.rs`
(Windows only), the badge in `src/badge.rs`, and the message after a reset in
`src/resets.rs` and `src/notify.rs`; colours and fonts are in `src/look.rs`. All draw the same
  `View` from `src/view.rs`. `--sample` shows made-up numbers in every part.
- Settings chooses the skin, light or dark, price decimals, how often numbers
  update, the tools to count and imports a usage file exported from
  Cursor. A Cursor team key is set up with the `tokhog` command for now.
- Choices and the cache are kept in the `tokhog` data folder (on Windows
  `%LOCALAPPDATA%\tokhog`).

Build it on Windows or macOS with `cargo run --release`, with the `tokhog`
folder next to this one. `src/worker.rs` runs the counter on its own thread,
`src/main.rs` is the window and its settings, `src/settings.rs` keeps the choices, `src/tray.rs` is the
tray icon. `measure.ps1` measures memory and processor use on Windows (untested).

`src/shell.rs` opens the window and `src/raster.rs` draws it without the graphics card,
because the card's driver alone took more memory than everything else. Only the part of
the window that changed is drawn again.

Runs on Windows. On macOS only the tests and a start on GitHub's Intel Mac. The fonts in `fonts/` are under the SIL Open Font License.

`notices.sh` writes the notices of all libraries, fonts and the price list with
`cargo-about`; ship its result and `LICENSE` with every build.

`src/update.rs` looks for new versions with `tokhog-update`, after the person said
yes. This needs a build with `TOKHOG_REPOSITORY` and `TOKHOG_KEY` set; without them
nothing about updates is shown. The version is in `Cargo.toml` and must be the same
as in `tokhog/crates/update`, where `CHANGELOG.md` is too. The pictures in `icons/`
are made from `tokhog-art.zip`; `icons/hogs.py` takes
over the hogs of the tools, `icons/pet.py` the desktop pet from `tokhog-pet.zip`, and `icons/living.py` draws the living hog and the signs on
the trophies.

Only one copy runs. Opening it again shows the open window, and a newer version
takes the place of an older one (`src/only.rs`), so raise the version in
`Cargo.toml` with every build that is given out.

Tool names belong to their owners. Tokhog is an independent project, not affiliated
with or endorsed by them.
