# CORVAX: Plan v1.1

> Find any peer by its key or by a topic, from any runtime, and open an encrypted connection to it: WebRTC everywhere, QUIC between native peers.
> The infrastructure introduces; the peers communicate.

The protocol is in [SPEC.md](SPEC.md) and usage in [README.md](README.md). This file holds scope, decisions and status.

## Scope

1. **Identity:** one seed gives an Ed25519 address and an X25519 key.
2. **Anchor book:** a verified, scored list of reachable peers, shared over every channel.
3. **Discovery by key:** signed Beacons in the DHT (pkarr-compatible).
4. **Signalling:** signed, sealed messages via inbox anchors, or over the mesh.
5. **Connection:** the same two channels over WebRTC, direct or through any third peer, or over QUIC between native peers (SPEC §16).
6. **Topic presence:** leased, signed provider records on storage peers.
7. **Topic broadcast:** short, signed, best-effort frames between topic neighbours. Native peers also have rooms, over QUIC (SPEC §16).
8. **Trystero transport:** Trystero rooms signalled over CORVAX, peer to peer (SPEC §10).
9. **One codebase, many hosts:** the JS core everywhere; a host supplies sockets (SPEC §11). Apps on this device find the local node.
10. **Local radios (apps):** BLE and Wi-Fi Direct between nearby devices (SPEC §12).
12. **Routing and store-carry-forward:** messages cross ≤ 4 hops of connected peers on demand; kept messages wait and travel with peers until they arrive (SPEC §13–14).
13. **Files:** any size, pulled in 1 MiB blocks over a connection of their own, hashed and written in place, resumed, relayed when they must be (SPEC §15).
14. **Local bridge (apps):** a web page on the device talks to one peer that the user allowed, through the app's connection (SPEC §17).
11. **Mesh services:** every peer is a small anchor for the peers connected to it: Beacons, anchor lists, message passing, topic storage. Links can be made by hand, with no anchor at all (SPEC §13).

**One kind of peer.** An anchor is a peer that is publicly reachable and expected to stay online. Nothing else distinguishes it.

**Never in scope:**
- anything on top of a DataChannel, except files (SPEC §15): the one bulk transfer everyone otherwise writes badly themselves
- history, group encryption, rooms (except plain signed messages to a topic between native peers, SPEC §16); durable messaging beyond kept messages (≤ 7 days, ≤ 4 KB, best effort)
- gossip of our own beyond bounded broadcast, routing beyond 4 hops or with idle announcements, reputation, incentives, telemetry, central services
- our own WebRTC or QUIC stack, raw QUIC in browsers, TURN, WebTransport, UPnP, DNS servers, ICMP; WebSocket except an anchor's `/relay` and the local bridge (SPEC §17)
- BEP 5 as a topic index; a second full implementation (the Rust port in `rust/` is a conformance-tested subset for devices that can't run JS)

## Decisions

| Decision | Why |
|---|---|
| Zero runtime dependencies, plain ESM, WebCrypto only | Runs unchanged everywhere; little to maintain |
| Mainline KRPC on UDP, HTTP and WebRTC | One protocol; joins a live DHT of millions of nodes |
| Separate X25519 key; sealed-sender signed messages | Standard crypto; sender attribution; no reflection |
| Full SDP offer/answer | Works across browsers and native WebRTC libraries |
| Relay through any peer by default; no TURN | Connects whenever any path exists, without relay servers |
| Anchors also relay over WebSocket (`/relay`), only as a last resort | Works where WebRTC can't (Workers); same bridge protocol, tight limits |
| HTTP POST + long polls | One client transport for every runtime |
| Any peer may store; placement 4 established-closest + 1 random | Uniform protocol; fresh keys can't eclipse a topic |
| Absolute `exp`, tombstones, skew from storage clocks | Replays can't revive a provider; bad clocks self-correct |
| Presence only `recent` / `expired` | A lease proves a recent publication, not that the peer is online |
| Broadcasts never stored | Durability is out of scope |
| `werift` as the default native WebRTC, injectable | Pure JS on Node, Bun and Deno |
| Messages ≤ 16 KB sealed | Fits any WebRTC offer, Trystero's included (its signals measure 150 B – 1 KB) |
| Trystero via its public `createTopicStrategy`, our own package | No fork, no relay; members by presence, signals mesh-first |
| One JS core + hosts, not a native rewrite (except Android, below) | One protocol implementation; apps stay small (system webview + a thin native shell) |
| The Android app is native: the Rust crates and native screens, no WebView | A phone app that a web page depends on must connect fast and survive in the background. The JS core stays the reference everywhere else, and desktop keeps it |
| The bridge is a WebSocket on 127.0.0.1, not WebRTC | Works after one question from the browser, with no signalling; the app does the networking |
| Apps live in `apps/` (moved from `sloev/corvax-native`) | One repo; the npm package still ships only the library |
| Peers serve what anchors serve, over WebRTC | A connected network survives losing every anchor; all nodes have the same features |
| Inbox anchors by XOR distance among the good ones; dead inboxes replaced | Load spreads over all anchors instead of the top two; peers stay reachable |
| Light on anchors: 50 s polls, deflated message bodies, candidates in the SDP or batched, Beacons cached 10 min, refresh every 30 min | One connection costs 2 messages (~1.6 KB) instead of 4+ (~3 KB); idle traffic halves. Negotiated by `v=2` in the Beacon, so older peers keep working |
| Peers remember anchors and peers across restarts; a backbone of 3 links with peer exchange (HyParView-style active/passive views) | The network grows with use, holds together without anchors, and heals by itself |
| Anchor lists sync through a Bloom filter of known keys; sends are hedged | A sync costs only what is new; one slow inbox doesn't delay a message |
| Routing on demand (`cx_path`), not by announcements | Reticulum-style next-hop tables without idle traffic: a path costs a few small queries when needed, nothing otherwise |
| Kept messages: sender-chosen expiry inside the seal; spray to ≤ 3 peers, ≤ 4 hops | Delivery without both ends online or any server; carriers learn only recipient and expiry; bounded load |
| `presence()` helps the mesh by default (`help: false` opts out) | Every open page strengthens the network |
| Inbox polls and relay hellos name the anchor (v 2) | A poll or hello can't be replayed elsewhere, an ack can't be forged |
| Files: the receiver pulls 1 MiB blocks; the sender hashes each on the way out; sinks write in place | Memory stays flat at any size (2 GB measured: 169 MB RSS for both peers and an anchor in one process); resume, relay → direct moves and relay pacing all fall out of "ask for what's missing"; the link is ready at once (no pass over the file first) |
| QUIC through iroh, in a crate of its own (`rust/corvax-iroh`) | Native peers get NAT traversal and relays that work today; the JS core and the small `corvax` crate stay as they are |
| The Beacon binds a QUIC endpoint to an address, and a signed hello proves both keys on every connection | Neither a copied Beacon field nor a stolen endpoint key is enough to pose as a peer |
| Rooms for native peers use iroh-gossip (`corvax-iroh`); the bounded broadcast of §7 stays for browsers | Goober Swarm's plaza needs 8 KB messages and many members; both exist in iroh-gossip, and signatures and limits are ours |
| Files on a connection of their own (`ap: "cxf"`), not the app's | A page that shares files and chats keeps the two apart; plain `accept()` never sees file connections |
| `connect()` publishes the caller first | The answer travels to the caller's inboxes; an unpublished caller only ever saw "no-answer" |
| Next for files: receivers serve blocks they hold (topic `cxf:<id>`, signed hash segments) | More receivers, more upload; the sender can leave once one full copy exists |

## One-shot plan v1.1

| # | Where | Work | Status |
|---|---|---|---|
| 1 | here | Messages ≤ 16 KB (library, native and Worker anchors, SPEC) | ✅ |
| 2 | here | `@sloev/trystero-corvax`: presence for members, announce over mesh + to members, signals over mesh links else inboxes; early-message buffer | ✅ |
| 3 | here | Tests: stock Trystero rooms (Node + werift; Chromium), join time, recovery with no anchor left | ✅ joined in 0.3 s (Chromium); re-signals over the mesh with the anchor gone |
| 4 | here | Host interface: `anchor.js` / `node.js` / `lan.js` free of Node APIs; `host-node.js` | ✅ |
| 5 | here | Local node: apps find `127.0.0.1:4799` (native by default, browsers `local: true`), never shared; loopback allowed on https pages | ✅ |
| 6 | here | SPEC §10–12, README, DOX, release job publishes the transport; `dist/corvax-node.min.js` (70 KB) for app hosts | ✅ (the transport's first npm version is published by hand) |
| 7 | apps/desktop | Desktop app (Tauri v2): the core in a hidden webview, Rust host (UDP, HTTP long polls, WebSocket, kv, DNS), tray, autostart, App Nap off; ≤ 8 MB | ✅ built on Linux: **4.6 MB**; run headless, it serves the node and other CORVAX apps use it as their local node. macOS/Windows not yet built |
| 8 | apps/android | Android app: native, on the Rust crates, with the local bridge (SPEC §17), updates from GitHub, no WebView. The radios (BLE, Wi-Fi Direct) and the local node come later | ✅ tried in an Android 15 emulator; the connection itself also on a real phone, on Wi-Fi and 4G |
| 9 | upstream | Trystero issue with design and numbers, then a PR as the maintainer prefers | after 2 releases of the transport |

## Status

- [x] **Node:** 64 tests (unit, integration, adversarial, WebRTC with `werift` and `node-datachannel`, Chromium, the homepage app, Trystero, mesh)
- [x] **No anchors at all** (`test/mesh.test.js`): peers linked by hand exchange messages, Beacons and topic records; two peers that share only a mutual peer find each other by topic, connect through it and stay connected when it leaves; also between two Chromium tabs with the only anchor shut down
- [x] **Bun 1.4 and Deno 2.9:** smoke test (anchors, messages, direct and relayed channels, topics)
- [x] **Live:** our Beacon round-trips through `relay.pkarr.org`; DNS TXT via DoH
- [x] **Homepage app:** DOX (overview + JS API reference) / APP / STATS; DOX first, then the last view remembered. APP: identity, peers with honest presence, messages and live chat, topics, follows, live-only updates, optional local node. Driven end to end in Chromium (`test/app.test.js`); no sideways scroll at 320–420 px
- [x] **Releases:** by hand: a green run of the `test` workflow started on `main` is `v0.1.<run>`: minified ESM bundle (~50 KB, 18 KB gzipped) published to npm as `@sloev/corvax` (and `@sloev/trystero-corvax`), GitHub release with bundle and tarball, `latest` tag moved, 10 newest kept. One way to load it everywhere: `cdn.jsdelivr.net/npm/@sloev/corvax@0.1/dist/corvax.min.js` in browsers, `npm i @sloev/corvax` elsewhere
- [x] **Helpers:** `presence(onCount)` (a live visitor counter in one call) and `room(name, onMessage)` (topic chat), in `src/kit.js`
- [x] **Live presence counter:** the homepage counts its viewers on topic `corvax-worker-home`: per-tab key, 2-min lease, pre-signed withdrawal sent on hide/close, live via one watch poll, no Beacon, inbox or WebRTC links
- [x] **Community anchors:** "Add an anchor" issue form → live `cx_hi` check commented on the issue → a maintainer's `accepted` label appends it to `anchors.txt`; each release bakes the lines that answer into `src/anchors.js`
- [x] **Files** (`test/file.test.js`, Chromium in `test/browser.test.js`): several files and empty ones, a dropped connection resumed, relayed then moved to direct, a folder saved with its paths and resumed after a restart, offsets past 4 GB, a file changing while shared; 64 MB tab to tab into OPFS. 2 GB disk to disk byte-identical with flat memory. `corvax send` / `corvax get`
- [x] **Public anchor** `https://corvax.supernihil.party` (and `corvax.sloev.workers.dev`, for released peers) (Cloudflare Worker, `worker/`): `test/worker-check.js` passes live; topic records persist in SQLite across evictions; zero-config peers bootstrap from it; its Beacons reach Mainline via the pkarr relay
- [ ] Firefox and WebKit (CI, run by hand), real Safari
- [ ] Two browsers on two real networks
- [ ] A live run on the Mainline DHT (needs outbound UDP)
- [ ] Apps ([`apps/`](apps/)): desktop on macOS and Windows; Android: a night in the background, a local node, offline mesh between two phones
