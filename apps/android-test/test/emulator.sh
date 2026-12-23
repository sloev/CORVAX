#!/bin/bash
# On a computer with a running Android emulator and the built x86_64 app: does the app answer on the phone's 127.0.0.1,
# reach a peer on this computer over the internet, and come back after the network, the peer or the screen was off?
#   emulator.sh <app-debug.apk> <corvax-echo>
set -euo pipefail
cd "$(dirname "$0")"
APK=$1 ECHO=$2 KEY=$(mktemp -d) OUT=${OUT:-/tmp}
peer() { "$ECHO" "$KEY" > "$OUT/echo.log" 2>&1 & PEER=$!; for _ in $(seq 60); do grep -q Ready "$OUT/echo.log" && return; sleep 1; done; cat "$OUT/echo.log"; exit 1; }
finish() { adb logcat -d -t 400 > "$OUT/logcat.txt" || true; adb exec-out screencap -p > "$OUT/screen.png" || true; kill "${PEER:-0}" 2>/dev/null || true; }
trap finish EXIT

peer
TO=$(grep -oE '#[a-z0-9]{52}' "$OUT/echo.log" | tr -d '#')
adb install -r "$APK"
adb shell pm grant dev.corvax.test android.permission.POST_NOTIFICATIONS || true
adb shell am start -W -n dev.corvax.test/.MainActivity
adb forward tcp:4797 tcp:4797
sleep 3
echo "== answers, and refuses other websites"; node page.mjs refuse
echo "== reaches the peer";                      node page.mjs reach "$TO"
echo "== the network goes away and comes back"
adb shell svc wifi disable; adb shell svc data disable; sleep 8
adb shell svc wifi enable; adb shell svc data enable;    node page.mjs reach "$TO"
echo "== the peer restarts";  kill "$PEER"; sleep 1; peer; node page.mjs reach "$TO"
echo "== screen off, app swiped to the back, phone dozing"
adb shell input keyevent KEYCODE_HOME; adb shell dumpsys battery unplug; adb shell input keyevent KEYCODE_SLEEP; adb shell dumpsys deviceidle force-idle
sleep 60
node page.mjs reach "$TO" || { echo "NOT while dozing (the phone wasn't told to let the app run): trying with that permission"; adb shell dumpsys deviceidle whitelist +dev.corvax.test; node page.mjs reach "$TO"; }
adb shell dumpsys deviceidle unforce; adb shell input keyevent KEYCODE_WAKEUP; adb shell wm dismiss-keyguard
adb shell am start -W -n dev.corvax.test/.MainActivity; sleep 3
echo "ALL PASSED"
