# CORVAX apps

Small native apps that run a [CORVAX](https://github.com/sloev/CORVAX) node on your computer or phone, in the background.

(Moved here from `sloev/corvax-native`, with their history. The Rust port is next door, in [`../rust`](../rust).)

> **Status:** every push that changes `apps/` builds the [`apps` release](https://github.com/sloev/CORVAX/releases/tag/apps):
> - **Windows:** `.exe` installer 1.6 MB
> - **macOS:** `.dmg` 6.8 MB, Apple silicon and Intel
> - **Linux:** `.deb` and `.rpm` 2.1 MB
>
> **Tested so far:** the Linux desktop app, run headless, served the node, and other CORVAX apps on the machine used it. Builds are unsigned.
>
> **Android** is a native app with releases of its own, and none of this page is about it: see [`android/`](android/).
>
> See [Build and test](#build-and-test).

## One codebase

The desktop app contains **no protocol code**. It runs CORVAX's own node bundle, `corvax-node.min.js` (70 KB, from each CORVAX release), inside the platform's built-in webview. It adds only a thin **host**: the five I/O operations of [SPEC §11](https://github.com/sloev/CORVAX/blob/main/SPEC.md#11-host-interface).

```mermaid
flowchart LR
    subgraph App
      W["System webview<br/>corvax-node.min.js + host-*.js"] <-- bridge --> N["Native host<br/>UDP · HTTP/WS · kv · assets"]
    end
    N <--> Net[(Internet / LAN)]
    Apps["Other apps and browsers on this device"] -- http://127.0.0.1:4799 --> N
```

- **WebRTC and crypto** come from the webview (Chromium on Windows, WebKit on macOS and Linux), so nothing heavy is bundled.
- **Other apps on the device** find the node at `http://127.0.0.1:4799` by themselves (CORVAX's local-node discovery), and use it as their inbox, storage and relay.
- **The UI** is the node's own homepage (DOX / APP / STATS), shown in a window.

| App | Shell | Background | Target size |
|---|---|---|---|
| `desktop/` | Tauri v2 (Rust), system webview | Tray icon, start at login, App Nap off on macOS | ≤ 8 MB (measured: 4.6 MB, Linux x64) |

## Layout

```
shared/host-bridge.js   the JS half of every host: turns bridge events into the SPEC §11 host interface
desktop/                Tauri v2: src-tauri/ (Rust host, tray), web/ (node.html: starts the node)
android/                the native Android app
```

## Build and test

`./fetch-corvax.sh` copies the CORVAX node bundle, library and logo from npm into `shared/corvax/`, and `shared/` into the desktop app.

- **Shared JS host (tested):** `node --test shared/test/bridge.test.mjs` runs the whole node through `host-bridge.js` against a simulated native side, and a normal CORVAX app uses it as its local node.

- **Desktop:** `cd desktop && npm i -g @tauri-apps/cli@2 && tauri build` (Linux needs `libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev`).
  - **Checked on Linux:** `cargo build --release` gives 4.6 MB.
  - **Run headless:** `xvfb-run` serves `http://127.0.0.1:4799/`, and two CORVAX peers with no anchor list find it as their local node and exchange a message (about 1 s).

**Acceptance tests (todo):**
1. **Size:** within the target above.
2. **Desktop:** the hidden window keeps the node running for 24 h with the lid closed and on battery.

Distribution: unsigned builds first.
