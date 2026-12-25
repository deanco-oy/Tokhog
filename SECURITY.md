# Security

## Report a problem in private

Please do not open a public issue for a security problem. Use GitHub's private form instead: **[Report a vulnerability](../../security/advisories/new)**. Only the maintainers can see it.

Tell us the version, your system, what happens and how to repeat it. Leave out real logs and keys. A made-up sample is enough.

Tokhog is a spare-time project, so we cannot promise a date. We will answer as soon as we can, tell you what we find, and credit you if you like.

## Which versions get fixes

Only the latest release. Please check that the problem is still there in it.

## What we want to know about

- Tokhog sends something, or contacts someone, that the [privacy section](README.md#privacy) does not mention.
- A key or message text ends up in a file, a picture or on the screen where it should not.
- An update is installed that was not signed for that version.
- A damaged or harmful log file can crash Tokhog, make it hang, or make it run something.
- Private mode shows money or project names.

## What we already know

- **The Windows programs are not signed.** Windows may warn you, and it cannot tell you who made the file. Download Tokhog only from this repository.
- **A harmful file next to the program could be loaded with it.** This applies to many programs that run without an installer. Keep Tokhog in a folder of its own, not in Downloads.
- **Saved totals are not encrypted.** They hold model names, session ids and paths, but no message text. Anyone who can open your user folder can read them, as they can the logs themselves.

## How updates are protected

The program has a public key built in. It installs a download only if it is signed with the matching private key, for exactly that file and version. The private key is never kept in this repository. The old version comes back if the new one does not start.
