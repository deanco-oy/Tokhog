#!/bin/sh
# Packs the window as an app for Macs: mac-app.sh PROGRAM VERSION RESULT.zip
set -e
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
app="$work/Tokhog.app/Contents"
mkdir -p "$app/MacOS" "$app/Resources" "$work/Tokhog.iconset"
cp "$1" "$app/MacOS/tokhog-window"
chmod 755 "$app/MacOS/tokhog-window"
sed "s/VERSION/$2/" "$here/Info.plist" > "$app/Info.plist"
sips -s format png "$here/../window/icon.ico" --out "$work/icon.png" > /dev/null
for size in 16 32 128 256; do
    sips -z $size $size "$work/icon.png" --out "$work/Tokhog.iconset/icon_${size}x${size}.png" > /dev/null
done
iconutil -c icns "$work/Tokhog.iconset" -o "$app/Resources/Tokhog.icns"
# Not Apple's signature, only the seal that newer Macs insist on.
codesign --force --sign - "$work/Tokhog.app"
codesign --verify --strict "$work/Tokhog.app"
ditto -c -k --keepParent "$work/Tokhog.app" "$3"
