# corvax-iroh

QUIC connections between [CORVAX](https://github.com/sloev/CORVAX) peers, through [iroh](https://www.iroh.computer):
connect to a peer by its CORVAX address, through NATs, and over a relay when there is no direct way. It implements the
same `Transport` and `Connection` traits as WebRTC in the [`corvax`](https://crates.io/crates/corvax) crate, as in
[SPEC §16](https://github.com/sloev/CORVAX/blob/main/SPEC.md).

```rust,no_run
use corvax::{conn::Transport, net::TcpNet, Identity, Peer};
use corvax_iroh::{Config, Quic};
use std::{sync::Arc, time::Duration};

# fn main() -> std::io::Result<()> {
# let (their_address, key) = (String::new(), [0; 32]);
let (peer, _events) = Peer::new(Identity::generate(), Arc::new(TcpNet));
peer.join("corvax-anchor:…");
let quic = Quic::bind(&peer, key, Config { listen: Some(vec!["my-app/1".into()]), ..Default::default() })?;
peer.publish(None)?;                                     // the Beacon now says how to reach us

let c = quic.connect(&their_address, Some("my-app/1"), Duration::from_secs(20))?;
c.send("hello".into())?;
while let Some(c) = quic.accept(Duration::from_secs(60))? { println!("{} connected", c.address()) }
# Ok(()) }
```

- **Keys:** `key` is the endpoint's own secret key: 32 random bytes, kept across restarts. It isn't the CORVAX seed.
  The Beacon ties the endpoint to the address, and both sides prove their address on every connection, so a copied
  Beacon or a stolen endpoint key is not enough to pose as someone.
- **One connection per peer and app protocol:** `connect` gives you the open one if there is one, also when both sides
  dial at the same moment. It closes when the last handle is dropped, when either side closes it, or after 10 minutes
  without a message (`Config::idle`).
- **Limits:** messages up to 1 MiB, 64 connections (`max_connections`), 4 MiB waiting in each direction
  (`max_waiting`): then the sender waits.
- **Async code:** use `Quic::start` and the calls that end in `_async`. The calls
  above block, and may not run on an async runtime's own threads.
- **An iroh endpoint of your own:** `Quic::on` uses it. Add `Quic::alpns()` to its protocols and hand those connections
  to `Quic::handle`. Give it `Relays` too: that saves megabytes an hour.
- **Network:** by default iroh's public relays and address lookup, which see who connects to whom, but not what is
  said. `Network::Loopback` uses neither, for tests on one machine.

## Messages to everyone in a topic

```rust,no_run
# use std::time::Duration;
# fn f(quic: corvax_iroh::Quic) -> std::io::Result<()> {
let room = quic.join("my-app/lobby")?;
room.joined(Duration::from_secs(30));                     // connected to at least one other member
room.send(b"hello, everyone")?;
while let Ok(m) = room.recv(Duration::from_secs(60)) { println!("{}: {:?}", m.from, m.body) }
room.leave();
# Ok(()) }
```

- **Size:** a message has 1 byte to 16 KiB (`MAX_ROOM_MESSAGE`).
- **Checked before you see it:** each message is signed by the CORVAX address in `from`. Forged, repeated and too large
  ones are dropped, and those more than 5 minutes old. So are those over 30 a minute from one sender; `send` refuses to
  go faster than that. `dropped()` counts them.
- **Native peers only.** These messages don't reach browsers. The broadcasts of the JS core (SPEC §7) are a different
  path, and nothing passes between the two.
- **Public:** anyone who knows the topic's name can join and read. There is no history, and no guarantee that everyone
  gets everything.
- **Bandwidth:** members pass messages on before they check them, so a member that floods the room still costs traffic.
- To be found, a peer must take connections (`listen`) and have published its Beacon since.

Native only: browsers and ESP32 keep using WebRTC. Needs Rust 1.91. MIT licensed.
