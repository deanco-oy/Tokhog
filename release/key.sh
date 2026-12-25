#!/bin/sh
# Writes the signing key from $SIGNING_KEY to the file $1, and checks that it belongs
# to tokhog.pub. Forgives spaces and empty lines from pasting. Never shows the key.
set -e
umask 077
here="$(cd "$(dirname "$0")" && pwd)"
long="$(printf '%s' "$SIGNING_KEY" | tr -d '\r' | grep -oE '[A-Za-z0-9+/]{150,}={0,2}' | head -1 || true)"
if [ -z "$long" ]; then
    if printf '%s' "$SIGNING_KEY" | grep -qF "$(sed -n 2p "$here/tokhog.pub")"; then
        echo "::error::TOKHOG_SIGNING_KEY holds tokhog.pub. It must hold tokhog.key."
    else
        echo "::error::TOKHOG_SIGNING_KEY is missing or does not hold what is in tokhog.key."
    fi
    exit 1
fi
printf 'untrusted comment: Tokhog signing key\n%s\n' "$long" > "$1"
try="$(mktemp -d)"
echo test > "$try/file"
if ! minisign -S -s "$1" -x "$try/file.minisig" -m "$try/file" < /dev/null > /dev/null 2>&1 ||
    ! minisign -V -p "$here/tokhog.pub" -x "$try/file.minisig" -m "$try/file" > /dev/null; then
    rm "$1"
    echo "::error::TOKHOG_SIGNING_KEY is not the key that belongs to tokhog.pub."
    exit 1
fi
echo "The signing key belongs to tokhog.pub."
