# CORVAX for Android

A web page on the phone talks to one computer that you allowed, and this app holds the connection ([SPEC §17](../../SPEC.md#17-local-bridge-a-web-page-and-one-allowed-peer)). Native: Android's own API and the Rust crates, no WebView and no libraries.

| Part | What |
|---|---|
| [`../../rust/corvax-bridge`](../../rust/corvax-bridge) | the WebSocket on 127.0.0.1:4799, the permissions, and the connection to the peer. A minute after the last website left, it leaves the network too, to save data |
| `rust/` | what Kotlin calls |
| `NodeService` | keeps it running, tells it about the network, and shows a website's question as a notification |
| `MainActivity`, `Chart` | the one screen, with each website's traffic: the last minute as small live lines, the last hour as charts |
| `Icons` | the websites' icons, from the websites themselves and from nowhere else |
| `Health` | the status in one color |
| `Starts` | whether it starts by itself: which of Android's messages arrived, what caused each start and how long it took. Also the way to the phone's own Autostart setting, which Android can't read |
| `Keys` | the phone's key, encrypted with Android's Keystore and never backed up |
| `Updater`, `KeepJob` | updates from GitHub, once a day on Wi-Fi; while a website is open only with the screen off. Every 15 minutes, start again if the phone kept CORVAX from starting after an update or a restart |

**Not in it yet:** messages, topics and files, being the local node for other apps, Bluetooth and Wi-Fi Direct.

## Build and test

- `./build.sh` makes an unsigned APK for phones. It needs `ANDROID_HOME` with an NDK, Rust with the Android targets, and Gradle.
- `test/emulator.sh` runs in CI, in an Android 15 emulator: the question, reconnecting after trouble, sleep, updates that must be refused and one that must not, a restart of the phone, and removing a website. The makers' Autostart screens aren't tested: an emulator has none.
- `cargo test -p corvax-bridge --manifest-path ../../rust/Cargo.toml` tests the bridge without Android.

## Release

1. Raise `corvaxCode` and `corvaxName` in `app/build.gradle.kts`, and merge.
2. On the computer that has the key: `./release.sh <run id of the "android" workflow>`. It signs that build, checks that the certificate is the registered one, and publishes it as `android-v<version>`. The fixed release `android` then points at it, and installed apps find it there.

The package name `io.github.sloev.corvax` and its certificate are registered with Google, for at most 50 devices until the developer account is changed to full distribution. Losing the key means that everyone has to install a new app.

The old preview app was `dev.corvax.node`. It uses the same port, so uninstall it.
