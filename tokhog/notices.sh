#!/bin/sh
# Writes the notices that have to come with the program to the file named in $1.
# Needs `cargo install cargo-about --features cli`.
set -e
cd "$(dirname "$0")"
{
    printf 'Tokhog contains the work of others under the licences below.\n\n'
    cat THIRD_PARTY.md
    printf '\n================================================================================\n'
    cargo about generate -m crates/cli/Cargo.toml about.hbs
} > "$1"
