# Rust

The [`corvax` crate](https://crates.io/crates/corvax) speaks the same protocol as the JS core and is checked against
the same test vectors, byte for byte. It lives in [`rust/`](https://github.com/sloev/CORVAX/tree/main/rust) with a
desktop CLI and ESP32-S3 firmware. For QUIC and messages to everyone in a topic, add
[`corvax-iroh`](quic.html).

Coming from 0.2? The [changelog](https://github.com/sloev/CORVAX/blob/main/rust/CHANGELOG.md) says what changed. Most apps
only need the new version number.

```toml
corvax = "0.3"            # with WebRTC (str0m, pure-Rust crypto); default-features = false leaves it out
corvax-iroh = "0.1"       # QUIC connections and rooms, through iroh (needs Rust 1.91)
```

## Modules

| Module | What |
|---|---|
| `crypto` | `Identity` (seed → Ed25519 + X25519), `seal` / `open` sealed messages (plain, compressed, kept), signatures |
| `record` | Beacons (make, verify, pack) and anchor lines |
| `peer` | `Peer`: join anchors, publish, resolve, listen to inboxes, `send`, `send_kept`, `post` to known keys, post boxes (`hold_at`), mesh queries |
| `topic` | topic ids, signed presence records (any Ed25519 key, through a closure), `publish` / `find` |
| `net` | the HTTP client trait (`Net`) and `TcpNet` (plain HTTP); bring your own HTTPS client |
| `conn` | one interface for connections on every transport: `Transport` and `Connection` |
| `rtc` | (feature `webrtc`) that interface over WebRTC DataChannels: `WebRtc` |
| `testing` | (feature `testing`) an anchor in memory, and the checks every transport must pass |

The crate is blocking and thread-based, so the same code runs on a desktop and on an ESP32 (ESP-IDF std). In async
programs, call it from `spawn_blocking`.

## A peer

```rust
use corvax::{Identity, Peer, net::TcpNet};
use std::sync::Arc;

let (me, events) = Peer::new(Identity::generate(), Arc::new(TcpNet));   // HTTPS anchors need your own `Net`
me.join("corvax-anchor:…@corvax.example.org:443;web=https://corvax.example.org");
me.set_fields(vec![("app".into(), "my-device".into())]);              // your own data in your Beacon
me.publish(Some("my-device"))?;
me.listen();                                                           // messages arrive on `events`
me.send(&their_address, serde_json::json!({ "hi": 1 }))?;
```

## Connections

Every transport opens connections by CORVAX address and moves whole messages, text or bytes. Over WebRTC:

```rust
use corvax::{conn::{code, Transport}, rtc::WebRtc};
let rtc = WebRtc::new(&me);                     // after me.publish() and me.listen()
rtc.listen(&["my-app/1"]);                      // plain connections, and those for this app protocol
let c = rtc.connect(&their_address, Some("my-app/1"), Duration::from_secs(20))?;
c.send("hello".into())?;                        // up to c.max_message(), at most 256 KiB
let reply = c.recv(Duration::from_secs(5));
c.close(code::DONE, "");
```

| | `WebRtc` (in `corvax`) | `Quic` (in `corvax-iroh`) |
|---|---|---|
| Talks to | browsers, JS and Rust peers | Rust peers |
| Largest message | 256 KiB | 1 MiB |
| Across home networks | not yet: it only offers local addresses | made for it, through iroh; not tested yet |
| When there is no direct way | fails | iroh's relays |
| Rooms | no | yes |

## HTTPS

`Net` is one method: `post(url, body, timeout) -> bytes`. With `reqwest` (blocking, or async through a runtime handle):

```rust
struct Https(reqwest::blocking::Client);
impl corvax::net::Net for Https {
    fn post(&self, url: &str, body: &[u8], timeout: Duration) -> std::io::Result<Vec<u8>> {
        let r = self.0.post(url).header("content-type", "text/plain").body(body.to_vec()).timeout(timeout).send()
            .map_err(std::io::Error::other)?;
        Ok(r.bytes().map_err(std::io::Error::other)?.to_vec())
    }
}
```

## Topics

```rust
use corvax::topic::{topic_id, Record, publish, find, LEASE_MS};
let t = topic_id("my-app/lobby").unwrap();
let rec = Record::make(t, my_pub, seq, now + LEASE_MS, |m| my_key.sign(m));
publish(&net, "https://corvax.sloev.workers.dev", &[rec], timeout)?;
let others = find(&net, "https://corvax.sloev.workers.dev", &[t], now, timeout)?;   // verified, live records
```

## ESP32-S3

```sh
cd rust/esp32
WIFI_SSID=… WIFI_PASS=… cargo run --release        # builds, flashes, opens the monitor
```

Status: the firmware doesn't build yet (str0m's DTLS certificate comes from `rcgen` → `aws-lc`, which has no Xtensa
support); messages, records and inboxes work without the `webrtc` feature. See `rust/README.md`.

## Conformance

`cargo test` in `rust/` checks every primitive against `test/vectors.json`, made by the JS core
(`node scripts/vectors.js`): identical keys, signatures, records and topic records; messages sealed in JS open in
Rust and the reverse. CI runs it whenever `rust/` or the vectors change.
