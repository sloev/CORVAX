# Apps

Small native apps run a CORVAX node in the background (tray icon or notification) and show the CORVAX app in a window.
Other apps and browser tabs on the device use it automatically as their local node.

| Platform | Download | Notes |
|---|---|---|
| Windows | [installer](https://github.com/sloev/CORVAX/releases/download/apps/CORVAX_0.1.0_x64-setup.exe) | 1.6 MB |
| macOS | [.dmg](https://github.com/sloev/CORVAX/releases/download/apps/CORVAX_0.1.0_universal.dmg) | Apple silicon and Intel, 6.8 MB |
| Linux | [.deb](https://github.com/sloev/CORVAX/releases/download/apps/CORVAX_0.1.0_amd64.deb) | .rpm under [all downloads](https://github.com/sloev/CORVAX/releases/tag/apps) |
| Android | [preview APK](https://github.com/sloev/CORVAX/releases/download/apps/corvax-android-preview.apk) | not yet tested on devices |

Source: [`apps/`](https://github.com/sloev/CORVAX/tree/main/apps) in this repo (Tauri for desktop, Kotlin for Android). They contain no protocol code: they run CORVAX's own node bundle in the system webview and add a thin native host (SPEC §11).

## Install

- **Windows:** run the installer. It is unsigned for now: choose “More info” → “Run anyway”.
- **macOS:** open the .dmg and drag CORVAX to Applications. It is unsigned for now: the first time, right-click CORVAX → Open.
- **Linux (.deb: Debian, Ubuntu, Mint):** `sudo apt install ./CORVAX_0.1.0_amd64.deb`
- **Linux (.rpm: Fedora, openSUSE):** `sudo dnf install ./CORVAX-0.1.0-1.x86_64.rpm`
- **Android:** open the APK and allow installing from this source when asked.

Start CORVAX from your apps menu. The node runs in the tray (menu bar on macOS): **Open CORVAX** shows the window,
and closing the window keeps the node running. Choose **Quit** in the tray menu to stop it.

## Uninstall

First choose **Quit** in the tray menu, so the node is not running.

- **Windows:** Settings → Apps → Installed apps → CORVAX → Uninstall.
- **macOS:** drag CORVAX from Applications to the Trash.
- **Linux (.deb):** `sudo apt remove corvax`
- **Linux (.rpm):** `sudo dnf remove corvax`
- **Android:** press and hold CORVAX → App info → Uninstall.

Uninstalling keeps the node's data, including its key (your address). To remove that too, delete:

| Platform | Data folder |
|---|---|
| Windows | `%APPDATA%\dev.corvax.desktop` |
| macOS | `~/Library/Application Support/dev.corvax.desktop` |
| Linux | `~/.local/share/dev.corvax.desktop` |
| Android | removed with the app |
