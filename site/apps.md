# Apps

Small native apps run a CORVAX node in the background (tray icon or notification) and show the CORVAX app in a window.
Other apps and browser tabs on the device use it automatically as their local node.

| Platform | Download | Notes |
|---|---|---|
| Windows | [installer](https://github.com/sloev/CORVAX/releases/download/apps/CORVAX_0.1.0_x64-setup.exe) | 1.6 MB |
| macOS | [.dmg](https://github.com/sloev/CORVAX/releases/download/apps/CORVAX_0.1.0_universal.dmg) | Apple silicon and Intel, 6.8 MB |
| Linux | [.deb](https://github.com/sloev/CORVAX/releases/download/apps/CORVAX_0.1.0_amd64.deb) | .rpm under [all downloads](https://github.com/sloev/CORVAX/releases/tag/apps) |
| Android | [preview APK](https://github.com/sloev/CORVAX/releases/download/apps/corvax-android-preview.apk) | not yet tested on devices |

Unsigned for now: on macOS right-click → Open the first time; on Windows choose “More info” → “Run anyway”.
Source: [`apps/`](https://github.com/sloev/CORVAX/tree/main/apps) in this repo (Tauri for desktop, Kotlin for Android). They contain no protocol code: they run CORVAX's own node bundle in the system webview and add a thin native host (SPEC §11).
