#!/bin/sh
# Copy the CORVAX node bundle, library and logo from npm into shared/corvax/, and shared/ into the desktop app.
#   ./fetch-corvax.sh [version]   (default: the latest release)
set -e
cd "$(dirname "$0")"                       # works from anywhere (CI runs it from the repo root)
V=${1:-$(npm view @sloev/corvax version)}
rm -rf shared/corvax && mkdir -p shared/corvax
curl -fsSL "https://registry.npmjs.org/@sloev/corvax/-/corvax-$V.tgz" | tar xz -C shared/corvax --strip-components=1 package/dist package/src package/assets
cp shared/corvax/dist/corvax-node.min.js shared/corvax/
app=desktop/web/shared
rm -rf "$app" && cp -r shared "$app" && rm -rf "$app/test"
echo "CORVAX $V"
