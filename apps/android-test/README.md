# Android test app

Answers one question ([#29](https://github.com/sloev/CORVAX/issues/29)): can a website reach a CORVAX app on the same
phone, and a computer at home through it? It isn't the CORVAX app, and it is never released.

```
Website in the browser  --WebSocket on 127.0.0.1:4797-->  this app  --QUIC-->  corvax-echo on a computer
```

- `rust/`: the core. It lets in [one page](https://goober-swarm.github.io/corvax-test/) and only passes numbers to the
  peer, which come back. `corvax-echo` is that peer. `host` runs the core without Android.
- `app/`: a foreground service of type `specialUse` (no time limit) and one native screen.
- `./build.sh [arm64-v8a] [armeabi-v7a] [x86_64]` builds the APK. `test/emulator.sh` tries it in an emulator; CI does both.

**What Android needs from an app that runs `corvax-iroh`:**
- Hand iroh the Java VM and the application context before the first endpoint (`install_android_jni_context`). Otherwise it can't read the phone's DNS servers.
- Tell the endpoint when the network changes (`Endpoint::network_change`), as Rust can't see that on Android. `Quic` has no
  call for it yet, so the app makes its own endpoint and uses `Quic::on`.
