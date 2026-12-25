# Changelog

## 0.11.0

Your saved numbers:

- Removing an added folder no longer deletes the usage kept from logs that a tool deleted. What came only from that folder stops counting, also while its drive is not connected.
- A folder that belongs to two tools, or that is added for the wrong tool, no longer counts twice or takes usage away from the right tool.
- `tokhog forget-deleted --tool` forgets only the tools you name. Before, it forgot all of them. Options that it would have ignored are now an error.
- The window and the command line can run at the same time without losing usage from deleted logs.

Numbers:

- Kimi Code, OpenClaw, Hermes Agent and Qwen Code: also counts what the tool asks by itself, for example to shorten a long chat.
- Hermes Agent: usage goes to the model that did the work, and stays when you delete a session.
- OpenClaw: also reads its packed logs.
- Cline and Pi: fixes imported tasks that counted twice, and a session folder of your own that was not found.
- Cursor: a request that Cursor corrects later no longer counts twice, and an empty answer no longer deletes what was fetched before. Importing a file without usage now says so.
- Knows the price of more spellings of model names.

Faster:

- Much less work in the background: a new log, or an answer still being written, no longer makes Tokhog go through everything again.
- Saves only what is new instead of its whole file of many megabytes, in the window and on the command line.

Window:

- Tokhog Wrapped no longer prints two lines over each other on the card with your numbers.
- Logs that change during a long read are counted right after it, and the More page and "last used" are up to date then.
- Board shows whole dates and the names of limits, and Headline keeps long names apart from the time.
- Dropping a Cursor file on any page shows how it went.
- A minimized window comes back when you open it from the tray.

Safer:

- Reads damaged databases and folders that do not answer without getting stuck.
- Private mode and shared pictures no longer show where a model's file lies, and private mode hides the folders you added.
- Tokhog closes properly while the pet is on.

Command line:

- `tokhog sessions` fits a usual terminal, and `tokhog limits` follows `--utc`.

## 0.10.0

New:

- Counts Pi.
- Settings tells for each tool whether its logs were found and when you last used it, or where Tokhog looked.
- More folders: add folders in Settings for logs kept in another place, or for a second profile.

Numbers:

- Cline: also counts its subagents, and requests that Cline removed from a task or used to shorten it.
- One odd or damaged entry no longer hides the rest of a tool's usage, and a log that cannot be read for a moment keeps the usage already known. Tokhog tells you about it.
- Use of a model without a known price is no longer shown as $0.00 in the picture of your week, on the More page and in Tokhog Wrapped. A price of 0 that a tool wrote down counts as no known price.
- `tokhog cursor sync --email` keeps that member's usage apart from the team's. The next sync of the whole team fetches 90 days again, to fill what may be missing.
- `tokhog forget-deleted` also works while the window is open.
- If the file with usage from deleted logs is damaged, Tokhog says so and keeps a copy instead of writing over it.

Smaller things:

- `--sample` no longer reads your logs or saves anything from them.
- A problem with a log stays on the screen until it is over.
- Limits that reset in 6 days or more show the date instead of only the weekday.
- Tables stay readable in a narrow terminal.

## 0.9.2

- The first release on GitHub. From now on Tokhog can look for new versions and install them, if you allow it.
- On a Mac, new tokens show within seconds also while a tool keeps its log open.

## 0.9.1

- Tiles gives every tool a box by its rank, so that small ones have room for their name, price, tokens and share.

## 0.9.0

- All five skins are easier to read. Classic has cards and a clearer font, Tiles and Board show whole names, and Receipt ends with a bar code.
- Settings, buttons and small print use the lettering of your skin and are larger.
- Every page opens at its top and remembers its own place.
- A limit no longer comes back after you switch its check off.
- Trophies stay won, with their clothes, when a tool deletes its old logs. Tokhog Wrapped shows only the trophies of its year.
- Writes less to the disk at the start.
- When a tool deletes its old logs, what they used now stays in your totals. `tokhog forget-deleted` starts over without them.
- Forked Kimi sessions no longer count twice, and neither does a Cursor request that is in both an exported file and the team's usage.
- A second Cursor export with the same file name no longer replaces the first.
- One-hour cache writes of OpenClaw and Command Code get their right, higher price.
- Finds the price for more ways of writing Claude model names, such as those of Amazon Bedrock and Cursor.
- Hermes shows its real number of requests, and its projects.

## 0.8.1

- Uses much less memory: Tokhog now draws its window by itself, without the graphics card.
- The desktop pet has new pictures: it swings its arms, blinks, looks around, and sits down to sleep.
- A damaged file of saved totals no longer stops Tokhog from starting. The first start of this version reads all logs once.
- Your choices survive a power cut while they are being saved.
- Switching private mode on also hides the note that tells where a picture was saved.

## 0.7.0

- Dress up your hog: each of the 16 trophies unlocks a hat or an outfit. It also wears them in Tokhog Wrapped.
- Desktop pet: turn it on and the hog walks above the taskbar while your tools work, and sleeps when they rest. Clicks go through it. On Windows only for now.
- Private mode: the eye at the top hides money and project names everywhere, also in pictures you share.
- Tokhog tells you when a full limit has reset.
- A badge for your README, such as "built with 2.0B tokens". It is made on your computer.

## 0.6.0

- New page "Hog". The hog gets rounder as you use tokens, sweats near a limit, sleeps when nothing runs and parties when a full limit is fresh again.
- Tokhog Wrapped: your year on six cards, to copy or save. They never show project names.
- Race of the week: your tools run against each other.
- 16 trophies to win, all worked out from your logs on this computer.
- Pictures to share come out larger and sharper.

## 0.5.0

- Every tool has its own hog, beside its name in all skins, the limits, the "More" page and the mini window.
- In Headline, the marker no longer touches the name above it.

## 0.4.0

- New page "More": what runs now, which tool has the most room left, whether your plans were worth it, and what this month would have cost on another model.
- Your week as a picture, to copy or save.
- A mini window with today's cost and your tightest limit. The small line beside the cross turns it on.
- The hog and the name are on top of every skin.
- In Headline, the marker no longer crosses the percentage.
- Pasting from other programs works in all fields.

## 0.3.0

- Tokhog can look for new versions on GitHub and install one when you click. It asks first whether it may.
- This page: what changed in each version.
- The hog is here, also by the clock.
- Pick your Command Code plan in Settings to see an estimate of its limits.

## 0.2.0

- New name: Tokhog. Your settings and saved totals move over by themselves.
- Uses much less memory, and writes to your disk once an hour instead of every 5 minutes.
- Starting it twice shows the open window instead of a second copy.
- Clearer words in Settings, above all for plan limits.

## 0.1.0

- Counts tokens and cost of your AI coding tools for today, this month and all time.
- Five skins, each light and dark.
- Plan limits with a warning before you run out, cost by project, budgets, cache savings and a warning for unusual use.
