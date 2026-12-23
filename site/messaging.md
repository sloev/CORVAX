# Topics and post boxes

## Topics

A topic is any name (`chess`, `my-app/lobby`): its id is `SHA-256("cx/topic:" ‖ normalized name)`. Joining one
publishes a **presence record**: signed by your key, valid for at most 10 minutes, renewed while you stay. Storage
peers (anchors and connected peers) keep records; readers verify each one, so nobody can claim to be someone else.

- `topic.search()` lists who is there now; `topic.subscribe()` follows changes (long polls on the storage peers).
- `topic.broadcast()` sends a short (≤ 1 KB) best-effort message to the topic's members, over the links between them.

Native Rust peers have one more way: **rooms** carry signed messages of up to 16 KiB between them. See
[QUIC and rooms](quic.html). Broadcasts and rooms are separate, and nothing passes from one to the other.

Any Ed25519 key can publish presence, not only a CORVAX identity: the Rust crate signs records through a closure, so
another system's key can be its own presence (Goober Swarm publishes its iroh endpoint id this way).

## Messages to peers that are offline

Messages go to the recipient's inbox anchors (from its Beacon). An inbox keeps a message for 2 minutes. For longer:

- **Kept messages** (`send(…, { keep })`, up to 7 days) wait on the sender's device and are retried, less and less
  often, until the recipient answers with a receipt. They also travel with the peers the sender meets.
- **Post boxes** (`cx_hold`): the sender also leaves its kept message at the recipient's inbox anchors, which keep it
  until it expires. It comes out with the recipient's next inbox poll, **even if the sender is offline by then**.
  Anchors that restart keep their post boxes (the Worker stores them in SQLite).

Limits per recipient: 64 messages and 1 MB in post boxes; each message at most 16 KB sealed. For anything bigger, send a file ([Files](files.md)).

```js
await me.send(address, { report }, { keep: 3 * 86400e3 })   // inbox now, post box for 3 days, retried until receipted
```

```rust
// Rust: to a recipient whose keys you already know, no Beacon lookup needed
peer.post(&their_key, &their_x, &[], serde_json::json!({ "report": 1 }), Some(3 * 86_400_000))?;
```

What an anchor learns from a post box: that a sealed message of some size waits for some address, and when it was
left. Not who sent it, and not what it says.
