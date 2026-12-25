#!/bin/bash
# On a computer with a running Android emulator: is a page let in only when the user allows it, does it reach a peer on
# this computer over the internet, does it come back after trouble, and does the app update itself?
#   emulator.sh <folder>    with 1.apk and 2.apk (two versions that look for updates at http://127.0.0.1:8088/), other.apk
#                           (as 2.apk, signed by somebody else) and echo (the example of rust/corvax-bridge)
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
cd "$1"
APP=io.github.sloev.corvax KEY=$(mktemp -d) OUT=${OUT:-/tmp/out} WEB=$(mktemp -d)
mkdir -p "$OUT" "$WEB/android" "$WEB/v2"
page() { node "$HERE/page.mjs" "$@"; }
peer() { ./echo "$KEY" > "$OUT/echo.log" 2>&1 & PEER=$!; for _ in $(seq 60); do grep -q Ready "$OUT/echo.log" && return; sleep 1; done; cat "$OUT/echo.log"; exit 1; }
finish() { adb logcat -d -t 1500 > "$OUT/logcat.txt" || true; shot last || true; for p in "${PEER:-}" "${SERVER:-}" "${STAY:-}" "${PORT:-}"; do [ -z "$p" ] || kill "$p" 2>/dev/null || true; done; }   # never kill 0: that is everybody
trap finish EXIT
shot() { adb exec-out screencap -p > "$OUT/$1.png"; }
screen() { adb shell uiautomator dump /sdcard/ui.xml > /dev/null 2>&1 || true; adb shell cat /sdcard/ui.xml; }
# wait until the screen shows a text; look further down, and then further up, when it isn't there
drag() { local h; h=$(adb shell wm size | tail -1 | grep -oE '[0-9]+$'); adb shell input swipe ${X:-20} $((h * $1 / 10)) ${X:-20} $((h * $2 / 10)) 600; }
sees() {
  local i; for i in $(seq 20); do
    local x; x=$(screen); grep -qF "text=\"$1" <<< "$x" && return
    # another app can freeze on a slow computer, and its box covers ours. CORVAX may not: see also the end
    if grep -q "isn't responding" <<< "$x"; then
      if grep -q "CORVAX isn't responding" <<< "$x"; then echo "CORVAX froze"; exit 1; fi
      at "$x" Wait; sleep 2; continue
    fi
    if [ "$i" -gt 11 ]; then drag 4 7; elif [ "$i" -gt 3 ]; then drag 7 4; fi; sleep 1
  done; echo "the screen doesn't show: $1"; screen | grep -oE 'text="[^"]+"'; exit 1; }
# tap the middle of a text on a screen that was read
at() { local b; b=$(grep -oE "text=\"$2\"[^>]*bounds=\"\[[0-9]+,[0-9]+\]\[[0-9]+,[0-9]+\]" <<< "$1" | head -1 | grep -oE '\[[0-9,]+\]\[[0-9,]+\]$' | tr -c '0-9\n' ' '); set -- $b; adb shell input tap $((($1 + $3) / 2)) $((($2 + $4) / 2)); }
tap() { sees "$1"; at "$(screen)" "$1"; }
# tap a button without a text, by what TalkBack says
press() {
  local i x; for i in $(seq 8); do
    x=$(screen | sed 's/content-desc="/\n&/g' | grep "^content-desc=\"$1" | head -1)
    [ -z "$x" ] || { at "$(sed 's/^content-desc="[^"]*"/text="THIS"/' <<< "$x")" THIS; return; }
    if [ "$i" -gt 4 ]; then drag 4 7; else drag 7 5; fi; sleep 1
  done; echo "no button: $1"; exit 1; }
version() { adb shell dumpsys package $APP | grep -m1 -oE 'versionCode=[0-9]+' | cut -d= -f2; }
start() { adb shell am start -W -n $APP/.MainActivity > /dev/null; }

peer
TO=$(sed -n 's/^Ready: //p' "$OUT/echo.log")
adb install -r 1.apk
adb shell pm grant $APP android.permission.POST_NOTIFICATIONS || true
adb shell dumpsys deviceidle whitelist +$APP > /dev/null
adb shell appops set $APP REQUEST_INSTALL_PACKAGES allow
adb shell settings put global animator_duration_scale 1
adb forward tcp:4799 tcp:4799
adb reverse tcp:8088 tcp:8088
start; sees Ready; shot home
echo "== no dot of the phone on the icon"
adb shell dumpsys notification --noredact | grep -E "mId='(running|asks|updates)2'" > "$OUT/channels.txt"; [ -s "$OUT/channels.txt" ] || { echo "no channels"; exit 1; }
if grep "mShowBadge=true" "$OUT/channels.txt"; then exit 1; fi
echo "== the logo moves"
adb exec-out screencap > a.raw; sleep 1.3; adb exec-out screencap > b.raw
python3 - <<'P'
a, b = open('a.raw', 'rb').read(), open('b.raw', 'rb').read()
w = int.from_bytes(a[:4], 'little') * 4
top, end = 16 + w * 150, 16 + w * 500          # below the clock, where the logo is
n = sum(x != y for x, y in zip(a[top:end:4], b[top:end:4]))
print(n, 'pixels changed'); assert n > 500
P
echo "== refuses what isn't a website, or isn't on this phone"; page refuse
echo "== asks, with a notification while the app is closed; then Allow"
adb shell input keyevent KEYCODE_HOME; sleep 1
page ask "$TO" "$KEY/token" > "$OUT/ask.log" 2>&1 & ASK=$!
for _ in $(seq 15); do adb shell dumpsys notification --noredact | grep -q "page.example wants to connect" && break; sleep 1; done
adb shell dumpsys notification --noredact | grep -q "page.example wants to connect" || { echo "no notification"; exit 1; }
adb shell am start -W -a android.intent.action.VIEW -d corvax://open > /dev/null
sees "page.example wants to connect"; shot question; tap Allow
wait $ASK || { cat "$OUT/ask.log"; exit 1; }; cat "$OUT/ask.log"
echo "== the next time without a question"; page reach "$TO" "$KEY/token"
start; sees "page.example/"; shot allowed
echo "== dark"; adb shell cmd uimode night yes; sleep 2; start; sees Ready; shot dark; adb shell cmd uimode night no
echo "== the list and the chart, while a page talks"
page stay "$TO" "$KEY/token" > "$OUT/stay.log" 2>&1 & STAY=$!; sleep 8
start; sees Connected; sees page.example/; shot list
press "Show the details of page.example/app"; sees "Connected directly"; shot details; sees "Last activity"; sees Computer; shot chart; press "Hide the details of page.example/app"
wait $STAY || { cat "$OUT/stay.log"; exit 1; }
echo "== the network goes away and comes back"
adb shell svc wifi disable; adb shell svc data disable; sleep 8
adb shell svc wifi enable; adb shell svc data enable; page reach "$TO" "$KEY/token"
echo "== the peer restarts"; kill "$PEER"; sleep 1; peer; page reach "$TO" "$KEY/token"
echo "== the phone sleeps"
adb shell input keyevent KEYCODE_HOME; adb shell dumpsys battery unplug; adb shell input keyevent KEYCODE_SLEEP; adb shell dumpsys deviceidle force-idle; sleep 45
page reach "$TO" "$KEY/token"
adb shell dumpsys deviceidle unforce; adb shell dumpsys battery reset; adb shell input keyevent KEYCODE_WAKEUP; adb shell wm dismiss-keyguard

echo "== updates: none that is damaged, cut off or signed by somebody else"
(cd "$WEB" && exec python3 -m http.server 8088 > "$OUT/web.log" 2>&1) & SERVER=$!
offer() { # <apk> <sha256> <size>
  cp "$1" "$WEB/v2/corvax.apk"; echo "{\"versionCode\":1000,\"versionName\":\"9.9.9\",\"minSdk\":26,\"url\":\"http://127.0.0.1:8088/v2/corvax.apk\",\"sha256\":\"$2\",\"size\":$3}" > "$WEB/android/latest.json"; }
sha() { sha256sum "$1" | cut -d' ' -f1; }
look() { : > "$OUT/web.log"; adb shell cmd jobscheduler run -f $APP 1; for _ in $(seq 20); do grep -q corvax.apk "$OUT/web.log" && break; sleep 1; done; grep -q corvax.apk "$OUT/web.log" || { echo "it didn't look"; exit 1; }; sleep 6; }
OLD=$(version)
offer 2.apk "$(printf 0%.0s $(seq 64))" "$(stat -c %s 2.apk)"; look; start; sees "Looking for updates failed: the download is damaged"; adb shell input keyevent KEYCODE_HOME
offer 2.apk "$(sha 2.apk)" 99999999; look; start; sees "Looking for updates failed: the download was cut off"; adb shell input keyevent KEYCODE_HOME
offer other.apk "$(sha other.apk)" "$(stat -c %s other.apk)"; look; start; sees "Looking for updates failed: the download is signed by somebody else"; adb shell input keyevent KEYCODE_HOME
[ "$(version)" = "$OLD" ] || { echo "it installed something"; exit 1; }
echo "== updates: the right one, without a tap"
offer 2.apk "$(sha 2.apk)" "$(stat -c %s 2.apk)"; look
for _ in $(seq 40); do [ "$(version)" = 1000 ] && break; sleep 1; done
[ "$(version)" = 1000 ] || { echo "still version $(version)"; exit 1; }
echo "== and it runs again by itself, with its key and what was allowed"; page reach "$TO" "$KEY/token"
start; sees "Updated to 9.9.9"; shot updated
if screen | grep -q "kept CORVAX from starting"; then echo "it says that the phone blocks it"; exit 1; fi
echo "== the startup check knows what started it"
# in a dialog, a swipe has to be inside it
tap "Startup check"; X=500 sees "Works: Android told CORVAX about the last update"; X=500 sees "Not known yet. Restart the phone"; X=500 sees "Started by itself, after an update"; shot startup; tap Close
echo "== the phone restarts, and it runs again by itself"
adb reboot; sleep 10; adb wait-for-device
for i in $(seq 90); do [ "$(adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ] && break; sleep 2; done
adb forward tcp:4799 tcp:4799; adb reverse tcp:8088 tcp:8088
for i in $(seq 60); do adb shell dumpsys activity services $APP 2>/dev/null | grep -q NodeService && break; sleep 2; done
adb shell dumpsys activity services $APP | grep -q NodeService || { echo "it didn't start with the phone"; exit 1; }
page reach "$TO" "$KEY/token"
adb shell wm dismiss-keyguard; start; tap "Startup check"; X=500 sees "Works: Android told CORVAX about the last restart"; X=500 sees "Started by itself, after the phone restarted"; shot restarted; tap Close
echo "== remove a website"
sees page.example; press Remove; sees "Remove page.example/app?"; shot remove; tap Keep; sleep 1; page reach "$TO" "$KEY/token"
sees page.example; press Remove; tap Remove; sleep 2
if page reach "$TO" "$KEY/token"; then echo "still allowed"; exit 1; fi
echo "== another app has the port"
adb shell am force-stop $APP
adb shell toybox nc -s 127.0.0.1 -p 4799 -L cat > "$OUT/port.log" 2>&1 & PORT=$!     # its adb stays open: a phone may end what a closed one left behind
for i in $(seq 20); do adb shell cat /proc/net/tcp /proc/net/tcp6 | grep -E ":12BF [0-9A-F]+:0000 0A" >> "$OUT/port.log" && kill -0 $PORT && break; sleep 0.5; done      # 12BF is 4799, 0A is listening
kill -0 $PORT || { echo "the other app didn't get the port"; cat "$OUT/port.log"; exit 1; }
start; sees "Another app is in the way"; shot port
adb shell pkill -f 4799 || true; adb shell input keyevent KEYCODE_HOME; sleep 1; start; sees Ready
echo "== CORVAX never crashed or froze"
if adb logcat -d -b events -b crash | grep -E "am_(crash|anr).*$APP|Process: $APP"; then exit 1; fi
echo "ALL PASSED"
