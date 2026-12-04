# Overview

CORVAX lets people and programs **find each other by a key or a topic** and **talk directly**, from any runtime: browsers,
Node, Bun, Deno, Rust (desktops, servers, ESP32) and small native apps. No account, and no central server required.

{{diagram}}

## The ideas

- **Addresses are keys.** Your address is an Ed25519 public key (52 characters), made on your device from a 32-byte
  seed. Nothing to register, and it never expires.
- **Anchors only introduce.** An anchor is an ordinary peer that strangers can reach (UDP and HTTP on one port, or
  HTTPS only, like the Cloudflare Worker). It keeps your **Beacon** (a small signed record: how to reach you), an
  **inbox** for messages to you, **post boxes** for when you're offline, and **topic** records. Anyone can run one,
  none is trusted: everything it holds is signed by its owner and checked by its reader.
- **Messages are sealed.** End-to-end encrypted (X25519 + AES-GCM) and signed (Ed25519). Anchors see only that some
  message waits for some address.
- **Connections are direct.** Two peers signal through messages and open a WebRTC DataChannel: direct when possible,
  otherwise relayed by another peer (never by the anchor's data path).
- **Topics** are leased, signed presence ("I'm in *chess* for the next 10 minutes") plus short best-effort broadcasts.
- **It heals itself.** Every peer does for its connected peers what an anchor does, remembers the anchors and peers it
  meets, and keeps a few links to them, so the network keeps working when anchors go away.

## Where to start

| You want to… | Read |
|---|---|
| use CORVAX in a web page or Node app | [Getting started](start.html), then the [JavaScript API](api.html) |
| use it from Rust (or an ESP32) | [Rust](rust.html) |
| reach peers that are offline, find peers by topic | [Topics and post boxes](messaging.html) |
| run a node or an anchor | [Run a node](node.html) |
| get the desktop or Android app | [Apps](apps.html) |
| implement CORVAX in another language | [Protocol](protocol.html) and the test vectors (`test/vectors.json`) |
