# Changes to the Rust crates

## corvax-iroh 0.1.2

- Uses about 70% less data while it runs. iroh (1.7 and before) measures the network every 23 seconds with new
  connections to every relay. `Quic::start` and `Quic::bind` now let it know only the relay it is connected to.
- `Relays` does the same for an iroh endpoint of your own (`Quic::on`).

## corvax-iroh 0.1.1

- `Quic::network_changed`: tell it that the device moved to another network. Only Android needs it.
- `Link::received`: the bytes that arrived, to see early that a connection is dead.
- Fixed: the code and reason of a close could get lost, and closing took 2 seconds, when the other side answered before
  the closing side had noticed its own request.

`corvax-bridge` is new and not published: it lets a web page talk to one allowed peer, for the CORVAX apps (SPEC §17).

## corvax 0.3.0, corvax-iroh 0.1.0

**New in `corvax`**
- `conn`: one interface for connections on every transport (`Transport`, `Connection`), with app protocols, close codes,
  limits and direct or relayed paths (SPEC §16).
- `rtc::WebRtc` is that interface over WebRTC. Messages up to 256 KiB; the sender waits when too much is queued.
- For transports outside this crate: `Peer::set_transport_field`, `Peer::resolve_again` and `Peer::mesh_reply`.
- Feature `testing`: an anchor in memory, and the checks every transport must pass.

**New crate `corvax-iroh`**
- QUIC connections between native peers through iroh, by CORVAX address, with NAT traversal and relays.
- Rooms: signed messages to everyone in a topic, up to 16 KiB.

**Changed in `corvax`**
- `Conn::close`, and closing in general, first sends what is queued, for up to 2 seconds. In 0.2 that was lost.
- An app that leaves more than 16 MiB unread loses the connection.
- A WebRTC offer for an app protocol (`ap`) that nobody listens for is ignored, as SPEC §7 says. 0.2 took it as a plain
  connection.
- `peer::Inner` has a new public field.

### Moving from 0.2

1. Set `corvax = "0.3"`.
2. Identities, Beacons, messages, post boxes, topics and the `Net` trait are unchanged. So are `Peer::connect`,
   `Peer::accept` and the events `Open`, `Data` and `Closed`. An app that uses only these needs no other change.
3. New code should use `rtc::WebRtc` or `corvax_iroh::Quic` instead of those events. While a `WebRtc` listens, incoming
   connections go to its `accept`, not to the events.
4. 0.2 and 0.3 talk to each other: no message or record changed.

An app that runs an iroh endpoint of its own for its peers can go over step by step: `Quic::on` uses that endpoint beside
the app's own protocols. The app's iroh key stays the same, and its peers get to know it from the CORVAX Beacon.

### Publishing (the owner does this, by hand)

Pull requests check it with a dry run. From a checkout of `main`, in `rust/`:

```
cargo publish -p corvax -p corvax-iroh
```

Cargo publishes `corvax` first and waits for it, since `corvax-iroh` needs it.
