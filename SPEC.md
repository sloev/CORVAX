# CORVAX protocol `cx/1`

The complete wire protocol. It only grows: fields and queries never change meaning, and unknown ones are ignored.

`‖` = concatenation · `z32` = z-base32 (`ybndrfg8ejkmcpqxot1uwisza345h769`) · `b64` = base64url without padding · strings are UTF-8 · times are ms since the epoch unless stated otherwise.

## 1. Peers and anchors

There is one kind of peer. Every peer speaks the whole protocol and MAY store, serve, relay and broadcast.

An **anchor** is a peer with an independently reachable public endpoint (UDP and HTTP on one port number, verified by a stranger via `cx_check`) whose operator is expected to keep it online. That is an operational expectation, not a guarantee: the network depends on no single anchor.

Anchors have no authority. Everything they hold is signed by its owner and verified by its reader.

An **HTTPS-only anchor** (e.g. the Cloudflare Worker in `worker/`) serves everything that runs over HTTP: inboxes, topic storage, `cx_anchors`, the `/relay` WebSocket, and Beacons, which it mirrors to Mainline through a pkarr relay. It has no UDP, so no DHT routing, STUN or `cx_check`. Its line uses port 443 and `web=`.

## 2. Identity and records

```
seed      32 random bytes (the only secret)
ed key    HKDF-SHA256(seed, info "cx/ed25519")   →  address = z32(ed_pub)   (52 chars)
x key     HKDF-SHA256(seed, info "cx/x25519")
```

**Beacon:** a pkarr signed packet, i.e. a BEP 44 mutable item at `SHA1(ed_pub)`.
```
wire  sig 64 ‖ seq 8 (big-endian, µs) ‖ v       sig = Ed25519("3:seq" ‖ bencode(seq) ‖ "1:v" ‖ bencode(v))
v     DNS response (≤ 1000 B) of TXT records named "_cx", each "key=value":
      x=<b64 x_pub>   c=<anchor line of an inbox> (0–2)   v=2 (reads compressed bodies and batched candidates)
      q=<b64(QUIC endpoint ID 32 ‖ sig 64)>  accepts connections over QUIC (§16)
      other keys: application data
```

**Anchor line** (≤ 255 chars):
- Format: `corvax-anchor:<z32 ed_pub>@<ip | [ipv6] | dns name>:<port>[;web=<https origin>][;q=<0-100>]`.
- Readers find lines in any text with `corvax-anchor:[^\s"'<>\`]+` and strip trailing `.,;:!?)]}`.
- A line is only a claim until `cx_hi` succeeds. A `web=` whose host isn't public is dropped (except for LAN lines).

**Message** (≤ 16384 B, enough for a full WebRTC offer):
```
wire   eph_x 32 ‖ iv 12 ‖ AES-256-GCM(K, inner ‖ Ed25519(inner))
K      HKDF-SHA256(X25519(eph, x_pub of recipient), info "cx/msg" ‖ eph_x ‖ recipient x_pub)
inner  bencode { from: ed_pub, to: ed_pub, id: 16 B, ts, body: JSON }
       or, to a recipient whose Beacon has v ≥ 2 and when smaller: z: deflate-raw(JSON) instead of body (inflates to ≤ 64 KB)
```
Accept a message only if the signature is valid, `to` is you, `|now − ts| < 10 min`, and `id` is new.

## 3. Transports

Every transport carries bencoded KRPC (`{t, y:"q", q, a}` → `{t, y:"r", r}` | `{t, y:"e", e:[code, text]}`):

| Transport | Framing | Notes |
|---|---|---|
| UDP | one datagram | a datagram with first byte < 2 and the STUN cookie at bytes 4–7 is STUN (binding replies) |
| HTTP `POST /krpc` | one body, one reply | `Content-Type: text/plain` (no CORS preflight), ≤ 24 KB, refused before it is read in full. A repeated `t` from the same IP within 60 s gets the cached reply. `get`, `put` and `get_peers` are recursive (the peer does the DHT work; no token); `get` also carries `k` (the public key) so HTTPS-only anchors can ask a pkarr relay |
| WebRTC | text frame `"K" ‖ b64(bencode)` | on a connection's `cx` channel or a topic link: `cx_hi`, `cx_tpub`, `cx_tfind`. A topic link also carries `"M" ‖ JSON` app messages, attributed to the link's verified peer (mesh delivery, §10) |
| BLE, Wi-Fi Direct | §12 | local radio links between nearby devices (apps) |

Errors: 201 generic · 202 rate limited · 203 protocol · 204 unknown or disabled · 206 bad signature · 302 stale.

**`GET /`:** `text/plain` anchor lines (own line first), or, when `Accept` includes `text/html`, an HTML shell with `<script src="/cx/app.js">` followed by the same lines in `<pre id="anchors">`. `Vary: Accept`. `GET /cx/*.js` serves the library. Every response carries `Access-Control-Allow-Origin: *` and `Access-Control-Allow-Private-Network: true`.

**Local node:** apps look for a node on `http://127.0.0.1:4799` first (`cx_hi`, ≤ 800 ms) and use it as their first inbox, store and relay; native runtimes by default, browsers with `local: true`. The entry is LAN-only and never shared.

## 4. Queries

| Query | Request → reply | Notes |
|---|---|---|
| `ping`, `find_node`, `get_peers`, `announce_peer` | BEP 5 | anchors announce on `SHA1("corvax anchors v1")` |
| `get`, `put` | BEP 44 | Beacons |
| `cx_hi` | `{n ≤ 64 B}` → `{k, sig, line?, st?, rl?}` | `sig = Ed25519("cx-hi" ‖ n)`; `st: 1` = stores topic records; `rl: 1` = WebSocket relay at `/relay` |
| `cx_anchors` | `{me?}` → `{a}` | own line + best 32 + 8 random lines; `me` introduces the caller |
| `cx_check` | `{k, port, hport}` → `{udp, http, ip, by}` | asks a different anchor (`cx_probe`) to `cx_hi` the caller |
| `cx_probe` | `{ip, port, hport, k}` → `{udp, http}` | only for callers that are verified anchors |
| `cx_send` | `{to, msg}` → `{queued}` | inbox: 120 s, ≤ 64 messages and ≤ 1 MB per key, deduplicated by SHA-256 |
| `cx_hold` | `{to, msg, exp}` → `{held}` | post box for an offline recipient (§14): kept until `exp` (≤ 7 days), then gone; ≤ 64 messages and ≤ 1 MB per key, deduplicated by SHA-256; error 202 when full. Held messages come out with the recipient's `cx_listen` polls like any other, and are deleted when acknowledged (`after`). Anchors that restart keep them |
| `cx_listen` | `{k, ts, sig, after?}` → `{msgs: [{seq, msg}]}` | HTTP. With `v: 2`: `sig = Ed25519("cx-listen:" ‖ ts ‖ ":" ‖ after ‖ ":" ‖ z32 key of this anchor)`, so a poll can't be replayed at another anchor and its ack can't be forged (without `v`: the old `"cx-listen:" ‖ ts`, accepted for older clients). ±300 s. `seq` = max(previous + 1, unix ms), so it keeps rising across anchor restarts. Deletes `seq ≤ after`; waits `w` seconds when idle (≤ 55, default 25; clients ask for 50); a newer poll for `k` ends the older one |
| `cx_tpub` | `{r: [record ≤ 32]}` → `{ok: [status], now}` | §6 |
| `cx_tfind` | `{t: [id ≤ 16]}` → `{r, now}` | live records, ≤ 100 per topic, newest first |
| `cx_twatch` | `{t: [id ≤ 64], c?, w?}` → `{c, r, snap?, now}` | HTTP long poll (`w` as in `cx_listen`), §6 |

## 5. Anchor book

- **Per entry:** `verified` (a `cx_hi` with a random nonce succeeded), `storage` (`st`), EWMA α = 0.2 of probe success per service (`http`, `udp`), `rtt`, `first`, `lastOk`. A line whose `cx_hi` shows a different key is dropped.
- **Score:**
  - unverified: `min(hint, 50)`
  - verified: `round(100 · ok · (0.6 + 0.4 · √min(1, days_known / 7)))`, where `ok` = `http` for browsers and `max(udp, http)` for natives
- **Limits:** ≤ 1000 entries; drop when score < 10 and no success for 7 days.
- **Every 10 min, anchors:** probe 64 entries (≤ 16 unverified) and pull `cx_anchors` from 3 random anchors.
- **Peers:** keep 2 inbox anchors; every 30 min they pull `cx_anchors` from one and re-verify. Among anchors within 20 points of the best score, a peer takes the 2 XOR-closest to its own key, so peers spread over all good anchors. An inbox whose poll fails 3 times in a row is replaced and the Beacon republished. Bootstrap probes explicitly given anchors first, in rounds, until it has an inbox.
- **Bootstrap sources:**
  - cache, built-in list, explicit lines, any URL with anchor lines
  - TXT `_corvax-anchors.<domain>` (DoH JSON in browsers)
  - `cx_anchors`
  - natives only: Mainline `get_peers`, UDP `CX?` to `255.255.255.255` / `239.255.42.99` port 4798 (reply ≤ 1200 B of lines), mDNS TXT `_corvax._udp.local`
- **Reachability check:** native peers `cx_check` at start and every 30 min. Reachable over UDP and HTTP → anchor (listed, DHT server, `announce_peer`).

## 6. Topics

**Topic id:**
```
id     = SHA-256("cx/topic:" ‖ normalize(name))     normalize: NFKC, trim, collapse spaces, lowercase; 1–200 B
```

**Provider record:**
```
record = bencode { t: id, k: ed_pub, seq, exp, sig }    sig = Ed25519("cx-topic" ‖ bencode{ t, k, seq, exp })
```
- `seq` increases per (t, k); `exp ≤ now + 10 min` (a publisher may choose a shorter lease, ≥ 10 s).
- A tombstone has a higher `seq` and `exp ≤ now`. Publishers sign it together with each record, so withdrawing needs no async work: browsers send it on `pagehide` with `fetch(…, { keepalive: true })` to the storage peers that took the record.
- Presence is `recent` while `exp > now` (skew-corrected), otherwise `expired`.

**Storage** (any peer). `cx_tpub` statuses, checked in order:

| Status | When |
|---|---|
| `bad` | signature or sizes are wrong |
| `future` | `exp > now + 11 min` |
| `stale` | stored seq is higher |
| `dup` | same seq |
| `expired` | `exp < now − 60 s` and nothing is stored |
| `full` | a new (t, k) would exceed 64 topics per k or 50 000 records |
| `ok` | otherwise |

- **Retention:** live records are kept until `exp + 60 s`, tombstones for 11 min (so older records can't be replayed). Storage that restarts (e.g. the Worker) reloads both.
- **Event log:** each `ok` appends `{n, t, record}`; ≤ 10 000 entries and 30 min. The cursor is `"<epoch>:<n>"`, with the epoch random per start.
- **`cx_twatch`:**
  - a missing, foreign, future or trimmed cursor gets `{snap: 1, r: live records, c}`
  - otherwise it gets the newest record per (t, k) after `c`
  - when there are none, it waits ≤ 25 s, then 2 s more after the first match (coalescing)

**Placement:**
- **Publish:** 4 XOR-closest (`ed_pub ⊕ id`) *established* storage peers (score ≥ 75; fresh keys fill in only if fewer exist), plus 1 random other. Up to 8 are tried; also the publisher's own store and its topic neighbours.
- **Renew:** at half the shortest lease (default every 5 min) ± 20 %, batched per storage peer.
- **Clock skew:** `skew` = median of (peer `now` − local midpoint) over 8 replies; one retry after `future`/`expired`.
- **Search:** own store + neighbours + 6 closest established + 2 random. Readers verify every record.
- **Watch:** one `cx_twatch` per storage peer covering all of a reader's topics that map to it (each topic's 4 closest). A peer is skipped for 5 min after 3 failures.

## 7. Connections over WebRTC

What a connection offers on every transport, and connections over QUIC, are in §16. Over WebRTC, each connection is standard WebRTC with negotiated DataChannels id 0 (payload) and id 1 `cx` (control). Signalling uses messages (§2) sent to the inboxes in the callee's Beacon:

```
{cx:"offer", sid, sdp, p: "app"|"relay"|"topic", tp?, ap?}   {cx:"answer", sid, sdp}   {cx:"busy", sid}   {cx:"cand", sid, c, m, i}
```
`ap` (≤ 32 chars) names an app protocol on an `app` connection, e.g. `"cxf"` for files (§15). It is handed only to an acceptor of that protocol; a peer without one ignores the offer. `via?` (below) carries `ap` the same way. The offerer publishes its Beacon before offering, since the answer is sent to its inboxes.
To keep traffic through anchors low: candidates found within 150 ms ride inside the offer/answer SDP, and later ones go out in batches every 150 ms as `{cx:"cand", sid, cs: [[c, m, i] ≤ 32]}` when the other side has v ≥ 2 (an offer says `v: 2` itself). Beacons are cached for 10 min and re-read once when sending fails.
`sid` = b64(9 random bytes). `relay` and `topic` connections are not handed to the app. Direct attempts time out after 10 s.

**Through a third peer C** (fallback):
1. A → B: `{cx:"via?", sid, e: eph_a, via: [≤ 8 addresses], p, tp?}`.
2. B → A: `{cx:"via", sid, e: eph_b, c}` or `{cx:"via-no", sid}`. B picks C: one it is connected to, otherwise the first it can reach directly.
3. A and B each send C, on its `cx` channel, `{"cx":"bridge","sid","to"}`. C pairs requests with the same `sid` that name each other over two different connections, and answers `bridged` (or `bridge-no`); `unbridge` ends it.
   **Last resort:** when no peer path exists, C may be an anchor with `rl: 1`, reached over a WebSocket at `GET /relay`. The client first sends `{"cx":"hello","v":2,"k":b64(ed_pub),"ts","sig":b64(Ed25519("cx-relay:" ‖ ts ‖ ":" ‖ z32 key of this anchor))}` (±300 s; without `v` the old `"cx-relay:" ‖ ts`), then the same bridge messages and frames as on a `cx` channel.
4. Frames: `sid 9 ‖ ctr 8 ‖ AES-256-GCM(K_dir, iv 0⁴ ‖ ctr, type ‖ data)`, with `K_a2b`/`K_b2a` = HKDF(X25519(eph_a, eph_b), "cx/relay" ‖ sid ‖ "a2b"/"b2a"). Counters only increase. C only sees ciphertext.

**Topic links:**
- ≤ 4 per topic and ≤ 16 per peer, opened to `recent` providers with `p: "topic"`, only by peers that subscribe to broadcasts (presence-only readers open none).
- A peer accepts only if subscribed to broadcasts and below both limits, otherwise it answers `busy`.
- If both sides dial at once, the lower address wins.

**Broadcast frame** (binary, on a topic link):
```
frame = bencode { t, id: 16 B, ts, from, body ≤ 1024 B, p: sender's record for t, hop 1–4, sig }   ≤ 4096 B
sig   = Ed25519("cx-tb" ‖ bencode{ t, id, ts, from, body })        hop is not signed
```
- **Drop when:** `t` is not the link's topic, `id` was seen (cache 10 min), `now − ts > 2 min` or `ts − now > 60 s`, the sizes are wrong, `sig` is bad, `p` is not a live record (±60 s) for `t` and `from`, or the sender sent more than 10 frames per topic in the last minute.
- **Otherwise:** deliver, and if `hop > 1`, forward with `hop − 1` to ≤ 3 random other links of `t` (never back, never to `from`). The origin sends to all its links with hop 4.
- **Broadcasts are never stored.** No history, acknowledgements, ordering or late-join delivery.

## 8. Limits

| Area | Default |
|---|---|
| HTTP per IP | token bucket, burst 120, 4/s; costs: `put` 6, `cx_check` 12, `cx_tpub` 2, `cx_send`/`get`/`get_peers`/`cx_tfind` 1, others 0.5; ≤ 64 open long polls |
| DHT | K = 8, α = 3; ≤ 1000 routing entries; items 2 h; ≤ 200 peers per info_hash, 30 min; tokens SHA1(secret ‖ 10-min window ‖ ip), current or previous window |
| Beacons | republished every 30 min |
| Relaying | browsers ≤ 2 sessions at 256 kbit/s, natives ≤ 16 at 2 Mbit/s; bursts above 2× close the session; ≤ 1 GB per hour; idle 120 s; frames ≤ 16 KB. Worker anchor: ≤ 4 sessions at 256 kbit/s, ≤ 200 MB per hour, per IP ≤ 2 open relay sockets and ≤ 6 new per minute |

## 9. `RTCPeerConnection` contract

Any W3C-compatible object works. CORVAX uses only:
- `new RTCPeerConnection({ iceServers })`
- `createDataChannel(label, { negotiated: true, id })`
- `createOffer`, `createAnswer`, `setLocalDescription`, `setRemoteDescription`, `addIceCandidate`, `close`
- `localDescription`, `remoteDescription`, `onicecandidate`
- channels: `send`, `binaryType`, `readyState`, `onopen`, `onmessage`, `onclose`

## 10. Trystero over CORVAX

`@sloev/trystero-corvax` implements Trystero's topic strategy (`createTopicStrategy`) on CORVAX, peer to peer:

| Trystero | CORVAX |
|---|---|
| room (root topic `r`) | topic `"trystero:" ‖ r`: presence (lease, default 10 min) + broadcast links |
| announce `{peerId}` | broadcast over the room's links, and a message to each `recent` member; repeated to newcomers on sight |
| signal to peer topic `p` | to the address that sent from `p`: over its topic link when open (§3 `"M"`), else its inboxes |

Body of every message: `{ tr1: 1, t: topic, st: sender's own topic, m: Trystero payload }`. The receiver maps `st` → the sender's verified address (message signature or link), so replies need no lookup and cannot be redirected. Messages for a topic not yet subscribed are kept 10 s and replayed on subscribe. Trystero encrypts signals with the room key; CORVAX seals them again for the recipient. Once a room has links, re-signalling needs no anchor.

## 11. Host interface

A node's I/O comes from a host; everything else (`node.js`, `anchor.js`, `lan.js`, the library) is shared. `src/host-node.js` is the Node/Bun/Deno host; desktop and Android apps provide their own:

| Member | Contract |
|---|---|
| `udp({ port, address, reuse, group, broadcast }, onmessage(bytes, { address, port }))` | → `{ port, send(bytes, port, host), close() }` |
| `http({ port, address }, handle, onsocket(path, ws))` | serve HTTP: `handle(req)` → `res`; WebSocket upgrades arrive framed as `{ send, close, onmessage, onclose }`. → `{ close() }` |
| `asset(name)` | package files: `src/*.js`, `assets/logo/*` → bytes |
| `kv(dir?)` | → `{ get(name) → string \| null, set(name, value) }` (seed, anchor cache) |
| `dnsTxt(name)` | optional: TXT records (anchor discovery) |

`req = { method, path, headers (lower-case), ip, port, body(max) → bytes, signal }` (`signal` aborts when the client leaves; it ends long polls); `res = { status, headers, body }`.

## 12. Local radio links (apps)

Nearby devices extend the mesh without internet or an access point.

- **BLE:** service `c0a40001-0c0a-4c58-8000-00000000c0a4`; advertisement service data = first 8 bytes of the public key. Characteristic `…0002` (write without response) and `…0003` (notify) carry KRPC (§3) in chunks: `seq (1 B) ‖ flags (1 B: 1 = last) ‖ payload ≤ MTU − 5`; a message is ≤ 16 KB. Used for presence, messages and signalling; bulk data moves to Wi-Fi. Hosts present a BLE peer to the core as the UDP address `ble:<id>`, so the DHT and every query run over BLE unchanged.
- **Wi-Fi Direct:** DNS-SD service `_corvax._udp` with one TXT string, the node's anchor line for the group address. Group members then speak UDP, HTTP and WebRTC over the group network.
- Found peers enter the anchor book as LAN entries (never shared). Offline, nearby nodes answer `get` from the Beacons they hold.

## 13. Mesh services: every peer is a small anchor

What an anchor does over HTTP, every peer also does for the peers connected to it, as KRPC over WebRTC (§3). A network of connected peers therefore keeps working with no anchor at all.

| Query (over any connection's `cx` channel or a relayed topic link) | Every peer answers |
|---|---|
| `get {k}` / `put {k, seq, sig, v}` | Beacons it holds (≤ 512, newest `seq` wins, verified). On every new connection both sides `put` their own Beacon |
| `cx_anchors {have?}` | its shared anchor list; both sides ask on connect, so anchor lists spread peer to peer |
| `cx_peers {}` | `{p: [ed_pub ‖ Beacon wire] ≤ 8}`: the Beacons of the peers connected to it (peer exchange) |
| `cx_send {to, msg, h?}` | `to` is itself: delivered. `to` is connected to it: passed on. Otherwise, if `h` > 1 and it knows a next hop: passed on with `h − 1` (`h` ≤ 4; without `h`: one hop). ≤ 100 passed on per 10 s; never if `relayFor` is off. Else error 204 |
| `cx_path {to, ttl ≤ 4, n: 8 B}` | `{h}`: its distance to `to` in hops. 1 if connected; else it asks ≤ 4 of its peers with `ttl − 1` and answers their best + 1, remembering that peer as its next hop for 5 min. Each `n` is answered once (no loops) |
| `cx_carry {p: [{to, exp, h, msg}] ≤ 16}` | `{ok}`: parcels to deliver, pass on or keep (§14) |
| `cx_tpub`, `cx_tfind` | topic storage (§6); publishers store on every connected peer too, and searches ask them |

**Clients:**
- **`resolve`:** asks anchors and connected peers together; the newest valid Beacon wins.
- **Sending a message** (§2):
  1. over an open connection to the recipient
  2. else to an inbox anchor from its Beacon
  3. else along a path of connected peers: `cx_path` finds the next hop, `cx_send` with `h: 4` follows it (routing on demand; nothing is announced or flooded while idle)
- **`publish`** succeeds when an anchor or a connected peer takes the Beacon.

**`have`** (every `cx_anchors`, also over HTTP and UDP): a Bloom filter of the anchor keys the asker knows (256 B, 3 probes: bytes 0–1, 2–3, 4–5 of the key, each mod 2048; its best 200 entries). The reply leaves out lines whose key is in it, so a sync costs only what is new.

**Memory:** a peer keeps what it learns and saves it within seconds of a change: its anchor book, and the Beacons of up to 64 peers it met (by connection or peer exchange).

**Backbone:** a peer keeps `mesh` connections (default 3; 0 for peers that don't listen or relay) to peers it remembers, most recently seen first:
- When it has fewer, on a lost link and every 5 min, it asks its peers `cx_peers` and dials (`p: "relay"`) up to 2 candidates. A candidate that fails 3 times is forgotten.
- A peer accepts such links up to 12 connections (browsers) or 64.
- So peers that share a mutual peer link up by themselves, and the network heals when peers or anchors leave.

**Hedged sends:** a message goes to the recipient's first inbox anchor; the second is tried when the first fails or stays silent for 700 ms. The first success wins (duplicates are dropped by message id).

Signalling (§7) uses messages, so two peers that share only a mutual peer can connect through it, and stay connected when it leaves.

**By hand** (no anchor, no network service): two codes carried over any medium make a direct connection.
```
code = "cx1" ‖ b64(bencode { k: ed_pub, sid, sdp, to, sig })     sig = Ed25519("cx-hand" ‖ bencode{ k, sid, sdp, to })
```
The invitation has an offer SDP with all ICE candidates and empty `to`; the reply has the answer SDP, the same `sid`, and `to` = the inviter's key. About 1,000 characters each.

**Any medium:** a Beacon as text is `"cxb" ‖ b64(ed_pub ‖ Beacon wire)`; a sealed message (§2) as text is `"cxm" ‖ b64(wire)`.

## 14. Store, carry, forward

A **kept message** is a message (§2) whose inner part also has `exp` (absolute ms, ≤ 7 days after `ts`): it is valid until `exp` instead of for 10 minutes. ≤ 4096 B sealed. As a **parcel** `{to, exp, h, msg}` it waits on the sender's device and travels with peers until it arrives:

- **Parcel id:** first 16 bytes of SHA-256(`msg`), hex. Carriers see `to` and `exp`; everything else is sealed.
- **Delivery:** to the recipient over an open connection (then the copy is dropped), else to its inbox anchors, retried after 30 s, 1 min, 2 min … up to hourly, since it may be offline.
- **Post boxes:** the sender also leaves its own parcel once with `cx_hold` at the recipient's inbox anchors (any sealed message ≤ 16 KB, not only parcels). It waits there until `exp`, so it arrives even when the sender is offline by the time the recipient comes back. Held messages are returned and acknowledged only by `cx_listen` with `v: 2` (signed for this anchor and this `after`), so a replayed old-style signature can't delete them. Anchors limit `cx_hold` per sender (IP): 600 messages and 8 MB a day, besides 64 messages and 1 MB per recipient.
- **Carrying:** on meeting a peer (every new connection, and each minute), a peer delivers the parcels addressed to it and hands over copies of ≤ 8 others with `cx_carry`. Each parcel goes to ≤ 3 peers per carrier and ≤ 4 hops (`h`).
- **Limits:** a carrier keeps ≤ 64 parcels (browsers) or 1024, ≤ 8 per recipient; when full, the soonest-expiring parcel of others makes room. `carry: false` carries for nobody. Parcels are saved like the rest of a peer's memory.
- **Receipt:** the recipient answers a kept message with the message `{cx:"got", id}` to its sender, which then drops its copy. It ignores copies it has already seen until `exp`.

## 15. Files

Files of any size go over an `app` connection with `ap: "cxf"` (§7), direct or relayed. The receiver pulls; the sender reads, hashes and sends each block only when it is asked for. No file data passes through an anchor's inbox.

```
block      1 MiB (2^20 B) of a file; the last one may be shorter; an empty file has one empty block 0
text       JSON control messages
  S → R    {t:"m", v:1, files:[{name, path, size, type, mtime}] ≤ 10000}    manifest: on open, and in reply to {t:"hi"}
  R → S    {t:"hi"}                                  ask for the manifest
  R → S    {t:"w", f, b:[block index] ≤ 64}          want: queued in order (≤ 256 queued)
  R → S    {t:"x"}                                   forget the queue
  S → R    {t:"e", msg}                              the sender can't go on (e.g. a file changed on disk)
binary     type 1 ‖ f u16 ‖ b u32 ‖ off u32 ‖ bytes  big-endian; type 1 = data at byte off of block b of file f,
                                                     type 2 = SHA-256 of the whole block (32 B, off 0), after its data
```

- **Sender:** reads block `b` of file `f` when it is wanted, hashes it in the same pass, and sends it in chunks of `min(maxMessageSize, 256 KB) − 11` bytes on a direct connection, keeping ≤ 8 MB buffered; on a relayed one in chunks of ≤ 16 000 B, paced to ≤ 28 KB/s (under every relay limit in §8). Files are read in place, never loaded whole; a file whose size or modification time changed is refused with `e`.
- **Receiver:** keeps ≤ 8 blocks in flight (2 relayed), checks each block against its hash (asks again on mismatch), and writes it at `b · 2^20` of the target. `path` is relative: readers drop empty, `.` and `..` parts and leading `/`.
- **Resume:** a lost connection is reopened (backoff 1–15 s, for 2 min); the receiver asks for the blocks it still lacks. While relayed, the receiver tries a direct connection every 30 s and moves the remaining requests to it.
- **Who may fetch:** anyone who knows the sender's address while it shares. Contents are protected in transit by the connection (DTLS, or the relay's end-to-end frames).

## 16. Connections on any transport

A connection joins two addresses. Today it runs over WebRTC (§7) or over QUIC between native peers. An app sees the same thing on both.

**What a connection offers:**

| Part | Contract |
|---|---|
| Peer | the other side's address, proven before the app sees the connection |
| Channels | two, both ways: `app` (the app's messages) and `cx` (control: mesh services, §13). Each is reliable and ordered. There is no order between the two |
| Message | text (UTF-8) or binary, kept whole, 1 B to `max`. An empty one isn't portable: some WebRTC libraries drop it |
| `max` | the largest message this connection takes: 1 MiB (2^20 B) on QUIC. On WebRTC, what the DataChannel takes (16 000 B when relayed as in §7), or 1 MiB when both sides announce `fr` |
| Transport | `webrtc` or `quic`, and whether the path is direct or relayed. For display only: it is never part of who someone is, and it may change while the connection is open |
| `ap` | the app protocol, as in §7 |
| Close | a code and a reason (≤ 128 B of UTF-8). WebRTC carries neither, so the other side sees code 0 and no reason |

- A connection proves who the other side is, and nothing more. It is not friendship and gives no permission.
- When a connection is lost, the sender can't tell whether its last messages arrived. An app that sends them again on a new connection may deliver them twice, so it gives its messages IDs and drops repeats.

**Long messages on WebRTC:** a peer that can join split messages puts `fr: 1` in its `offer` or `answer`. When both sides did, every message on `app` is sent as one or more binary DataChannel messages `flags 1 ‖ part`: bit 0 = last part, bit 1 = the message is binary. Parts of one message follow each other directly. Without `fr` on both sides, `app` carries raw messages as in §7, so older peers see no change. `cx` never changes.

**Closing without losing messages:** the side that closes ends its `app` stream after what it had queued, and waits up to 2 s for the other side to end its own. A side that reads the end of `app` ends its own `app` stream too. Then the first side closes the connection with its code and reason. (This is about QUIC. On WebRTC, the closer waits until its queue is empty and then closes the `app` channel.)

### Connections over QUIC

For native peers. Browsers can't open them and stay on WebRTC. A QUIC endpoint is an [iroh](https://www.iroh.computer) endpoint: it has an Ed25519 key of its own, whose public half is its **endpoint ID**, and both sides prove their endpoint ID in the TLS 1.3 handshake. Finding an endpoint by its ID, getting through NATs and falling back to a relay are iroh's work. An iroh relay sees only encrypted QUIC packets.

**Advertising:** the Beacon field `q` = b64(endpoint ID 32 ‖ sig 64), 128 characters.
```
sig = Ed25519 by the endpoint key("cx-quic" ‖ ed_pub)
```
Readers ignore a `q` that is malformed or whose `sig` doesn't match the Beacon's own key. So nobody can advertise an endpoint they don't hold, and a `q` copied into another peer's Beacon is worthless. A peer publishes `q` only while it accepts QUIC connections.

**Streams:** ALPN `cx/1`. The dialer opens two bidirectional streams. The first byte it sends on each names the channel, with the ids of §7: 1 = `cx`, opened first, and 0 = `app`, opened after the hello. Any other stream or byte closes the connection with code 3. Datagrams are not used.

**Frames:** after that first byte, both directions of both streams carry only frames:
```
frame = len u32 ‖ kind 1 ‖ data        big-endian; len = length of data, 1 to 2^20; kind 0 = text, 1 = binary
```
Another `len` or `kind` closes the connection with code 3, before any of the data is read. On `cx`, frames after the hello are the text frames of §3 (`"K" ‖ b64(bencode)`).

**Hello:** the first frames on `cx`, all binary, ≤ 1024 B each. D is the dialer, A the acceptor.
```
D → A   m1 = bencode { k: ed_pub of D, n: 32 random bytes, p: "app", to: ed_pub of A, ap? }
A → D   m2 = bencode { n: 32 random bytes, sig: Ed25519 by A("cx-quic-a" ‖ T) }
D → A   m3 = bencode { sig: Ed25519 by D("cx-quic-d" ‖ T) }
T       bencode { a: endpoint ID of A, d: endpoint ID of D, m: m1, n: n of m2 }
```
- Each side takes both endpoint IDs from its own QUIC connection, never from a message. A signature therefore counts for this pair of endpoints, these two addresses and these random bytes only. A hello that is recorded and replayed, or passed on by someone in the middle, fails.
- A signs only when `to` is its own address. Otherwise it closes with code 1, without saying who it is.
- D may send m3 and open `app` right after checking m2. A hands nothing to the app before m3 is checked.
- A hello that isn't finished within 10 s, or has a wrong signature, closes with code 3.
- `p` is `"app"`. Relay and topic links (§7) stay on WebRTC, and other values are refused with code 1.

**Close codes:** 0 done · 1 refused (not you, not accepting, or unknown `ap`) · 2 duplicate · 3 protocol error · 4 over a limit, try later. An unknown code counts as 0.

**One connection per pair and `ap`:** a peer that has one uses it and doesn't dial. If both dial at once, the lower address's attempt wins:
- A peer gets m1 from an address that it is itself dialling, or whose connection it dialled less than 10 s ago. If its own address is lower (comparing `ed_pub` byte by byte), it closes the incoming connection with code 2 and keeps its own. If not, it answers.
- When a hello is complete and another connection for the same pair and `ap` is open: if each side dialled one of them, less than 10 s apart, the one that the lower address dialled stays. Otherwise the newer one stays, since the other side dials only when it has none. The one that goes is closed with code 2.
- A dialer closed with code 2 waits for the other side's connection, for as long as its own attempt would have lasted.

**Which transport first:** QUIC when both sides have it, for 10 s. Then WebRTC, direct and then through a third peer, as in §7. A dial that is refused with code 1 isn't tried again on another transport.

**Changing keys:** a new endpoint key needs only a new Beacon with a new `q`. When a dial to a cached endpoint fails, the reader reads the Beacon again, once. A stolen endpoint key alone is useless, because the hello also needs the CORVAX key. A new CORVAX key is a new peer.

**Example** (all values hex unless noted). D has seed `01`×32 and the endpoint secret `03`×32. A has seed `02`×32 and the endpoint secret `04`×32. D's random bytes are `05`×32, and A's are `06`×32. An endpoint secret is a plain Ed25519 private key seed, not put through HKDF.
```
ed_pub D      f941d2343ef6347ae213d9dd670b13fdb18d7ae308ba9dad13b2237d2e00aa15
ed_pub A      92acf084d5f451e6da62327f2724a28826189d2d08818eee200ca6b3a4f8f8f9
endpoint D    ed4928c628d1c2c6eae90338905995612959273a5c63f93636c14614ac8737d1
endpoint A    ca93ac1705187071d67b83c7ff0efe8108e8ec4530575d7726879333dbdabe7c
q of A (b64)  ypOsFwUYcHHWe4PH_w7-gQjo7EUwV113JoeTM9vavnzn3t0_Tgr1q6hhMs6m7fhaqfDiWFQwGUg9SejEP7GrKXQdrlfZ1qNx
              VlDQEeh8Dy98q5jF6IAlRTWNnY-jFrYG
m1            64313a6b33323af941d2343ef6347ae213d9dd670b13fdb18d7ae308ba9dad13b2237d2e00aa15313a6e33323a050505
              0505050505050505050505050505050505050505050505050505050505313a70333a617070323a746f33323a92acf084
              d5f451e6da62327f2724a28826189d2d08818eee200ca6b3a4f8f8f965
m2            64313a6e33323a0606060606060606060606060606060606060606060606060606060606060606333a73696736343a03
              c5ee517c9b4efe6f6e8f0910b0889b73755aa0a175d5fc621b33dd4cb5cf9cfa944c7edf1c6fc94f4c6d73b6426ee0ae
              5c3361b53b9441bb3346687a116f0265
m3            64333a73696736343a95e3c556f179adccbc7cde6befb524541cb12843e105a376963557aae3567438b0dcfed9d94bff
              ab51ac6b003bebb4e10b15f0935e570160c714f75af323550b65
frame "hi"    00000002006869
m1 sent on cx 010000007d016431 … (the channel byte 01, the frame header, then m1)
```

### Rooms: messages to a topic between native peers

Everyone who joined the same topic name gets what any of them sends. iroh-gossip carries the messages over QUIC, so **only native peers with this transport take part**. The broadcasts of §7 are a different path, over WebRTC topic links, and nothing passes from one to the other.

- **Protocol:** iroh-gossip under the ALPN `cx-gossip/1`, with the topic id of §6 as its topic and a limit of 17 408 bytes per encoded message.
- **Members** are found through the presence records of §6: a member that takes connections publishes one, renews it every 5 min and withdraws it when it leaves. Readers go from the record's key to its Beacon, and from its `q` to the endpoint.

```
message = bencode { b: body 1–16384 B, f: ed_pub of the sender, i: 16 random bytes, s: sig, ts: ms }
sig     = Ed25519 by f("cx-gm" ‖ bencode{ b, f, i, t: topic id, ts })
```
- **Drop when:** it is malformed, the body is empty or too long, `ts` is more than 5 min from the reader's clock, (`f`, `i`) was seen in the last 10 min, the signature is wrong, or `f` sent more than 30 in the last minute. Only messages with a good signature count towards that.
- Every reader checks for itself. iroh-gossip passes messages on before they are checked, so these limits protect the app, not the bandwidth of the members.
- Messages are signed, not secret: joining takes only the name. No history, acknowledgements or ordering.

**Example:** topic `lobby`, the sender has seed `01`×32, `i` is `07`×16, `ts` is 1800000000000, and the body is `hi`.
```
topic id      9b084730117dfaf593a03d7a8d117189350e893d6e3a5c984b688ea7af443fb2
message       64313a62323a6869313a6633323af941d2343ef6347ae213d9dd670b13fdb18d7ae308ba9dad13b2237d2e00aa15313a
              6931363a07070707070707070707070707070707313a7336343a3f73aa75594324953260aaebfd70e8dd649b2ffd1c8d
              cb00cb3acde892c2af68a7372f3f5606ca51c234e9cb5e57a694ee7be61117677513dbe13c6ee4349e09323a74736931
              3830303030303030303030306565
```

## 17. Local bridge: a web page and one allowed peer

A CORVAX app on a device lets a web page on the same device talk to one peer that the user allowed. The page needs no key, no WebRTC and no anchors: the app holds the connection (§16). Nothing here goes over the network, except the connection to the peer.

**Where:** a WebSocket at `ws://127.0.0.1:4799/bridge`, on loopback only. The port is that of the local node (§3); an app may offer the bridge without being a node. The handshake is refused with HTTP 403 unless
- `Host` is `127.0.0.1` or `localhost` with the port. A name that somebody pointed at 127.0.0.1 (DNS rebinding) is refused.
- `Origin` is an `https` origin. The app takes the page's origin from this header only, never from a message.

**Frames:** text frames are JSON objects with a type `t`; unknown types and fields are ignored. Binary frames are the app's own binary messages.

**The first message is the page's,** within 10 s:
```
{ t: "hello", v: 1, to: address of the peer, ap: app protocol (§7), 1–64 printable ASCII, ask: 16–64 characters made at random by the page, token?, page? }
```
`page` is where the app's list opens the website: an address on the page's own origin, at most 1024 printable ASCII characters. The app leaves out any other.

| The app answers | Meaning |
|---|---|
| `{ t: "ask" }` | the user is asked now. The page waits, and may offer a link that opens the app |
| `{ t: "grant", token }` | the user allowed it. The page keeps `token` and sends it in every later `hello` |
| `{ t: "refused" }` then close | the user said no, or didn't answer within 2 min, or this origin was refused less than 1 min ago |
| `{ t: "busy" }` then close | another question is waiting, or too many pages are connected |
| `{ t: "removed" }` then close | the token isn't valid for this origin, address and `ap`. The page forgets it, and asks again only when the user wants to |
| `{ t: "bad" }` then close | not a valid `hello`, or a version the app doesn't speak: `v` holds the newest it does |

**A grant** is one origin, one address and one `ap`. Nothing else is reachable with it.
- The token is 32 random bytes in b64. The app keeps only its SHA-256. It is needed because another app on the device can send any `Origin` it likes.
- A page may leave while the user is asked, since opening the app hides it. The question stays open. A page that comes back with the same origin, address, `ap` and `ask` within 5 min of the answer gets the token, once.
- Until a page has a valid token, no answer depends on whether the peer exists, is online or is allowed for somebody else.

**With a grant,** the app connects to the peer and tells the page:
```
{ t: "state", state: "connecting" | "connected" | "offline" | "refused", path?: "direct" | "relayed" }
```
- `offline`: the peer didn't answer, and the app keeps trying, with pauses from 1 s up to 30 s, and at once after a change of network. `refused`: the peer said no (§16, code 1). The app tries again every 30 s.
- Each `connected` after a `connecting` is a new connection. What was under way on the one before may be lost.
- The connection is closed when the page leaves. The app also leaves the network, relay included, soon after the last page did, so that it costs no data while nobody uses it. Another page with a grant for the same address and `ap` takes the place of the one before, which gets `{ t: "replaced" }`. It connects again only when the user returns to it.

| Message | Direction | |
|---|---|---|
| `{ t: "send", id, d }` | page → app | send the text `d` to the peer |
| `{ t: "sent", id }` | app → page | handed to the connection. That doesn't prove that it arrived |
| `{ t: "lost", id, why }` | app → page | not sent: no connection, empty or over 1 MiB |
| `{ t: "data", d }` | app → page | a text message from the peer |
| binary frame | both | a binary message, unchanged. One that can't be sent is dropped |
| `{ t: "ping" }` → `{ t: "pong" }` | page → app | is the app still there? |

The app never sends a message again by itself. **For pages:** a browser may end the WebSocket of a page in the background without telling it in time, and sending on it then fails silently. When the page is shown again, send `ping` and open a new WebSocket if there is no `pong` within 2 s.

**Limits:** 16 pages at once, 4 per origin · one question at a time · frames of 6 MiB + 1 KiB (a message of 1 MiB can grow to six times that as JSON) · a page that takes nothing for 10 s is disconnected.

**Towards the peer,** the app uses an address of its own for the bridge. It is the same for every page, so a peer can recognise the device, and the user can show it to a peer that admits only known addresses.
