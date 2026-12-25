#!/bin/sh
# Writes the notices that have to come with the program to the file named in $1.
set -e
cd "$(dirname "$0")"
{
    printf 'Tokhog contains the work of others under the licences below.\n\n'
    cat ../tokhog/THIRD_PARTY.md
    for font in fonts/OFL-*.txt; do
        printf '\n================================================================================\nFont: %s\n\n' "$(basename "$font" .txt | sed 's/OFL-//')"
        cat "$font"
    done
    # The fonts inside egui, copied from its epaint_default_fonts.
    for font in fonts/egui/*.txt; do
        printf '\n================================================================================\nFont: %s\n\n' "$(basename "$font" .txt)"
        cat "$font"
    done
    printf '\n================================================================================\n'
    cargo about generate about.hbs
} > "$1"
