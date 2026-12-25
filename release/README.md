# How a release is made

For the owner of the repository.

1. Raise the version in `window/Cargo.toml` and `tokhog/crates/update/Cargo.toml` to the same number, run `cargo check` in both folders, and describe the changes at the top of `tokhog/crates/update/CHANGELOG.md`.
2. On GitHub, open **Actions**, **Release**, **Run workflow**. It tests, builds and signs everything and makes a draft release that only you can see.
3. Try the programs, then publish the draft.

## The signing key

Tokhog installs an update only if it was signed with the key that belongs to `tokhog.pub`. `make-key.cmd` made that key once, with [minisign](https://github.com/jedisct1/minisign) next to it. The key is stored as the secret `TOKHOG_SIGNING_KEY` of this repository, and the owner keeps a copy. It never goes into the files here. If it is lost, everyone has to download the next version by hand. If someone else gets it, they could sign a harmful update.
