#!/bin/bash
# Sign and publish the Android app. Only for the owner, on the computer that has the key:
#   ./release.sh <run id of the "android" workflow> [--dry-run]
# Needs gh (signed in) and Java 17 or later, no Android SDK. The key is found through
#   CORVAX_KEYSTORE (default ~/.config/corvax-signing/android-release.p12), CORVAX_KEYSTORE_PASSWORD_FILE (default beside it)
#   and CORVAX_KEY_ALIAS (default corvax)
set -euo pipefail
REPO=sloev/CORVAX APP=io.github.sloev.corvax
CERT=95453d0f61b17a30b754e616221375202a5d155208356ae728d670bd759b9566     # SHA-256 of the certificate registered with Google
APKSIG=https://dl.google.com/android/maven2/com/android/tools/build/apksig/8.13.2/apksig-8.13.2.jar
APKSIG_SHA=c070ed1394629d74641aa0906f60b2ffa1ee77e6366a1f93437f59717b1aeb89
KEYS=${CORVAX_KEYSTORE:-$HOME/.config/corvax-signing/android-release.p12}
PASSWORD=${CORVAX_KEYSTORE_PASSWORD_FILE:-${KEYS%.p12}.password}
RUN=${1:?the run id of an android workflow} DRY=${2:-} HERE=$(cd "$(dirname "$0")" && pwd)
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
stop() { echo "$*" >&2; exit 1; }

read -r COMMIT RESULT WORKFLOW < <(gh api "repos/$REPO/actions/runs/$RUN" --jq '[.head_sha, .conclusion, .path] | @tsv')
[ "$RESULT $WORKFLOW" = "success .github/workflows/android.yml" ] || stop "run $RUN is not a successful run of the android workflow"
gh run download "$RUN" -R "$REPO" -n corvax-android-unsigned -D "$T"
curl -fsSL -o "$T/apksig.jar" "$APKSIG"; echo "$APKSIG_SHA  $T/apksig.jar" | sha256sum -c --quiet
read -r PACKAGE CODE < <(java -cp "$T/apksig.jar" "$HERE/Sign.java" "$T/corvax-unsigned.apk" "$T/corvax.apk" "$KEYS" "$PASSWORD" "${CORVAX_KEY_ALIAS:-corvax}" "$CERT")
[ "$PACKAGE" = "$APP" ] || stop "not $APP"
NAME=$(python3 -c 'import json,sys; e=json.load(open(sys.argv[1]))["elements"][0]; assert e["versionCode"] == int(sys.argv[2]); print(e["versionName"])' "$T/output-metadata.json" "$CODE")
[[ $NAME =~ ^[0-9]+(\.[0-9]+)+$ ]] || stop "odd version: $NAME"
WAS=$(curl -fsSL "https://github.com/$REPO/releases/download/android/latest.json" 2>/dev/null | sed -n 's/.*"versionCode": *\([0-9]*\).*/\1/p' || true)
[ "$CODE" -gt "${WAS:-0}" ] || stop "version code $CODE is not higher than the published ${WAS:-0}"

TAG=android-v$NAME URL="https://github.com/$REPO/releases/download/android-v$NAME/corvax.apk"
SHA=$(sha256sum "$T/corvax.apk" | cut -d' ' -f1) SIZE=$(stat -c %s "$T/corvax.apk")
echo "{\"versionCode\": $CODE, \"versionName\": \"$NAME\", \"minSdk\": 26, \"url\": \"$URL\", \"sha256\": \"$SHA\", \"size\": $SIZE}" > "$T/latest.json"
echo "CORVAX $NAME ($CODE), $SIZE bytes, from $COMMIT"; cat "$T/latest.json"
[ "$DRY" = --dry-run ] && { cp "$T/corvax.apk" "corvax-$NAME.apk"; echo "Signed: corvax-$NAME.apk. Nothing published."; exit 0; }

NOTES="CORVAX for Android $NAME, an early version: it lets a website that you allow reach one of your computers.
Install: open corvax.apk on the phone and allow it. Android 8 or later. It updates itself.
The old preview app (dev.corvax.node) uses the same port: uninstall it first.
SHA-256: $SHA"
gh release create "$TAG" "$T/corvax.apk" -R "$REPO" --target "$COMMIT" --prerelease --latest=false --title "CORVAX for Android $NAME" --notes "$NOTES"
curl -fsSL "$URL" | sha256sum | grep -q "$SHA" || stop "the published file differs from ours: installed apps weren't told about it"
# last: this is what installed apps look at
gh release view android -R "$REPO" > /dev/null 2>&1 || gh release create android -R "$REPO" --target "$COMMIT" --prerelease --latest=false --title "CORVAX for Android" --notes "The newest version, always at the same address."
gh release upload android "$T/corvax.apk" -R "$REPO" --clobber
gh release upload android "$T/latest.json" -R "$REPO" --clobber
gh release edit android -R "$REPO" --title "CORVAX for Android $NAME" --notes "$NOTES"
echo "Published: https://github.com/$REPO/releases/tag/android"
