# QUIC and rooms (Rust)

[`corvax-iroh`](https://crates.io/crates/corvax-iroh) connects native Rust peers over QUIC, through
[iroh](https://www.iroh.computer), and sends messages to everyone in a topic. You use CORVAX addresses throughout, and
never need to touch iroh itself.

> **New, and not tested everywhere yet.** The tests run several peers on one machine. Connections between real home
> networks and through iroh's public relays haven't been tried.

```toml
corvax = "0.3"
corvax-iroh = "0.1"       # needs Rust 1.91
```

## Connect

```rust
use corvax::{conn::Transport, Identity, Peer};
use corvax_iroh::{Config, Quic};

let (me, _events) = Peer::new(Identity::generate(), net);         // net: your HTTPS client, see the Rust page
me.join("corvax-anchor:…");
let quic = Quic::bind(&me, key, Config { listen: Some(vec!["my-app/1".into()]), ..Default::default() })?;
me.publish(None)?;                                               // your Beacon now says how to reach you

let c = quic.connect(&their_address, Some("my-app/1"), Duration::from_secs(20))?;
c.send("hello".into())?;
let theirs = quic.accept(Duration::from_secs(60))?;              // the next connection a peer opened to you
```

`key` is the endpoint's own secret: 32 random bytes, kept across restarts. It is not your CORVAX seed.

## How it works

{{quic}}

1. A peer that takes QUIC connections names its endpoint in its Beacon, signed by that endpoint.
2. The caller reads the Beacon and dials. iroh looks for a direct way, and uses a relay when there is none.
3. Both sides sign a hello that covers both endpoints, both addresses and fresh random bytes.

So a copied Beacon, a repeated hello or a stolen endpoint key is not enough to pose as someone. The exact bytes are in
the [protocol](protocol.html), section 16.

- **One connection** per peer and app protocol, also when both dial at the same moment.
- **Limits:** messages up to 1 MiB, 64 connections, 4 MiB waiting in each direction. Then the sender waits.
- **Idle** connections close after 10 minutes without a message.
- **Relays:** by default iroh's public relays and address lookup. They see who connects to whom, but not what is said.

## Rooms

A room is everyone who joined the same topic name. Anchors list who is there, and the members pass messages on.

```rust
let room = quic.join("my-app/lobby")?;
room.joined(Duration::from_secs(30));                            // connected to at least one other member
room.send(b"hello, everyone")?;
while let Ok(m) = room.recv(Duration::from_secs(60)) { println!("{}: {:?}", m.from, m.body) }
room.leave();
```

- **Signed:** `from` is the CORVAX address that signed the message. Forged, repeated, too old and too large ones never
  reach your app.
- **Limits:** 16 KiB a message, and 30 messages a minute from each sender.
- **Public:** anyone who knows the name can join and read. There is no history, and no promise that everyone gets
  everything.
- **Native peers only.** `broadcast()` and `room()` in the [JavaScript API](api.html) are a different path.

## Which peers can talk

| | Browser, Node, Bun, Deno | Rust with `corvax` | Rust with `corvax-iroh` |
|---|---|---|---|
| Sealed messages, post boxes, topics | yes | yes | yes |
| WebRTC connections | yes | yes, where local addresses are enough | with `corvax`'s `WebRtc` |
| QUIC connections and rooms | no | no | yes |
