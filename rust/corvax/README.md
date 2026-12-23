# corvax (Rust)

[CORVAX](https://github.com/sloev/CORVAX) in Rust: find any peer by its key or by a topic, and talk to it, from
desktops, servers and small devices (ESP32). It speaks the same protocol as the JS core
([SPEC](https://github.com/sloev/CORVAX/blob/main/SPEC.md)) and is checked against its test vectors byte for byte.

- **Identity:** an Ed25519 address (52 chars) from a 32-byte seed; X25519 for sealed messages.
- **Beacons:** publish your record (inbox anchors, your keys, your own fields) and resolve anyone else's.
- **Messages:** sealed, signed, optionally compressed; inbox long polls; kept messages up to 7 days and
  **post boxes** (`cx_hold`): anchors keep a message for a peer that is offline.
- **Topics:** signed presence records (`cx_tpub` / `cx_tfind`), signed with any Ed25519 key through a closure.
- **Connections** by address, behind one interface (`conn::Transport` and `conn::Connection`): over WebRTC DataChannels
  (feature `webrtc`, default), via str0m with pure-Rust crypto, and over QUIC with
  [`corvax-iroh`](https://crates.io/crates/corvax-iroh).

```toml
corvax = { version = "0.3", default-features = false }   # without WebRTC
```

```rust
use corvax::{Identity, Peer, net::TcpNet};
use std::sync::Arc;

let (me, events) = Peer::new(Identity::generate(), Arc::new(TcpNet));   // bring your own HTTPS `Net` for public anchors
me.join("corvax-anchor:…@corvax.example.org:443;web=https://corvax.example.org");
me.publish(Some("my-device"))?;
me.listen();                                         // messages arrive on `events`
me.send(&their_address, serde_json::json!({ "hi": 1 }))?;
```

Connections, over WebRTC here and the same for every transport:

```rust
use corvax::{conn::Transport, rtc::WebRtc};
let rtc = WebRtc::new(&me);
rtc.listen(&["my-app/1"]);                           // take connections for this app protocol, and plain ones
let c = rtc.connect(&their_address, Some("my-app/1"), Duration::from_secs(20))?;
c.send("hello".into())?;
let reply = c.recv(Duration::from_secs(10));         // text or binary, or how the connection ended
```

Topics, for any Ed25519 key:

```rust
use corvax::topic::{topic_id, Record, publish, find, LEASE_MS};
let t = topic_id("my-app/lobby").unwrap();
let rec = Record::make(t, my_pub, seq, now + LEASE_MS, |m| my_key.sign(m));
publish(&net, "https://corvax.sloev.workers.dev", &[rec], timeout)?;
let others = find(&net, "https://corvax.sloev.workers.dev", &[t], now, timeout)?;   // verified, live records
```

What changed, and how to move from 0.2: [CHANGELOG](https://github.com/sloev/CORVAX/blob/main/rust/CHANGELOG.md).

Used by [Goober Swarm](https://github.com/goober-swarm/goober-swarm) to find other swarms and leave them post.
MIT licensed.
