<p align="center"><img src="assets/logo/animated_logo.gif" width="160" alt="CORVAX logo"></p>
<p align="center"><a href="https://supernihil.party/sites/corvax/">Website, docs &amp; live app</a> · <a href="https://crates.io/crates/corvax">crates.io</a> · <a href="https://www.npmjs.com/package/@sloev/corvax">npm</a> · <a href="https://buymeacoffee.com/sloev">Buy me a coffee ☕</a></p>

# CORVAX

Find any peer by its key or by a topic, from any runtime, and open an encrypted connection to it: over WebRTC everywhere, and over QUIC between native Rust peers. Direct when possible, otherwise relayed.

- **Addresses are keys** (Ed25519, 52 chars). Nothing to register, and they never expire.
- **No central server required.** Anchors are ordinary peers that others can reach; anyone can run one, none is trusted, and they only introduce peers (never in the data path).
- **Topics:** leased, signed presence plus short best-effort broadcasts.
- **Zero runtime dependencies, no build step.** Runs in browsers, Node ≥ 22, Bun and Deno.
- **Rust too:** the [`corvax` crate](https://crates.io/crates/corvax) (desktops, servers) speaks the same protocol, checked against the same test vectors.
- **QUIC and rooms for native peers:** [`corvax-iroh`](https://crates.io/crates/corvax-iroh) connects Rust peers through [iroh](https://www.iroh.computer), and sends signed messages of up to 16 KiB to everyone in a topic.

```mermaid
flowchart TB
    N["Anchor<br/>introduces peers"]
    J["Browser, Node, Bun, Deno<br/>@sloev/corvax"]
    J2["Another JS peer"]
    R["Rust app<br/>corvax + corvax-iroh"]
    R2["Another Rust app"]
    J -. find + signal .-> N
    R -. find + signal .-> N
    J <== "WebRTC (direct, or relayed by a peer)" ==> J2
    J <== "WebRTC (direct)" ==> R
    R <== "QUIC (direct, or through an iroh relay)" ==> R2
```

## Use

Browsers, no build step:

```html
<script type="module">
  import { Peer } from 'https://cdn.jsdelivr.net/npm/@sloev/corvax@0.1/dist/corvax.min.js'
</script>
```

Node ≥ 22, Bun, Deno and bundlers:

```sh
npm i @sloev/corvax   # then: import { Peer } from '@sloev/corvax'   (Deno: 'npm:@sloev/corvax')
```

A maintainer releases `0.1.N` by running the `test` workflow by hand on `main`; a green run publishes it (npm, plus a GitHub release with the bundle; the 10 newest are kept, `latest` tags the newest). `@sloev/corvax@0.1` follows them; pin with `@sloev/corvax@0.1.N`. The full docs, including the JS reference, are on every anchor's homepage under **DOCS** ([corvax.sloev.workers.dev/#docs](https://corvax.sloev.workers.dev/#docs)).

```js
const me = await Peer.create()                 // bootstraps from known anchors
await me.publish()                             // make your address resolvable
me.accept(({ from, channel }) => channel.onmessage = e => console.log(from, e.data))
const { channel } = await me.connect('<address>')
channel.send('hello')

const chess = await me.topic('chess')
await chess.publish()                          // presence: a 10-minute lease, renewed automatically
chess.subscribe({ presence: e => {}, message: m => {} })
await chess.search()                           // [{ address, presence: 'recent', expires }]
await chess.broadcast({ move: 'e4' })          // ≤ 1 KB, best-effort, never stored
```

### Rust

```toml
corvax = "0.3"            # with WebRTC (str0m); default-features = false leaves it out
corvax-iroh = "0.1"       # QUIC connections and rooms, through iroh (needs Rust 1.91)
```

```rust
let quic = Quic::bind(&peer, key, Config { listen: Some(vec!["my-app/1".into()]), ..Default::default() })?;
peer.publish(None)?;                                     // the Beacon now says how to reach us

let c = quic.connect(&their_address, Some("my-app/1"), Duration::from_secs(20))?;
c.send("hello".into())?;

let room = quic.join("my-app/lobby")?;                   // everyone who joins this name
room.send(b"hello, everyone")?;
```

Both sides prove their CORVAX address on every QUIC connection:

```mermaid
sequenceDiagram
    participant D as D (dials)
    participant N as Anchor
    participant A as A (accepts)
    A->>N: Beacon, with q = its QUIC endpoint, signed
    D->>N: Beacon of A?
    N-->>D: Beacon of A
    D->>A: QUIC connection (direct, or through an iroh relay)
    D->>A: hello: D's address, A's address, random bytes
    A->>D: random bytes, signed by A's address key
    D->>A: signed by D's address key
    Note over D,A: both addresses proven: app messages flow
```

In a room, anchors say who is there, and members pass the messages on to each other:

```mermaid
flowchart TB
    N["Anchor<br/>who is in the topic"]
    A["Rust peer A"] <== "signed messages over QUIC" ==> B["Rust peer B"]
    B <== "passed on" ==> C["Rust peer C"]
    A & C -.-> N
    B -. "I am here" .-> N
```

WebRTC and QUIC have the same interface in Rust, with the same tests. Browsers can't use QUIC here, and rooms reach
native peers only; [`room()` and `broadcast()`](#helpers) in JS are a different path.

**Status:** QUIC and rooms are new. The tests run several peers on one machine. Connections between real home networks
and through iroh's public relays are **not tested yet**. The Rust WebRTC only reaches peers whose local addresses it can
use, such as on the same network. The ESP32-S3 firmware doesn't build yet ([details](rust/README.md)).

More: [Rust docs](https://supernihil.party/sites/corvax/#docs/rust), [`rust/`](rust/) and the [changelog](rust/CHANGELOG.md).

### Helpers

A whole page with a live visitor counter (open it in two tabs):

```html
<p><b id="count">…</b> people here now</p>

<script type="module">
  import { presence } from
    'https://cdn.jsdelivr.net/npm/@sloev/corvax@0.1/dist/corvax.min.js'

  presence(n => count.textContent = n)
</script>
```

And a chat room: `const chat = await room('my-chat', (body, from) => …)`, then `chat.send({ text: 'hi' })`.

### Files of any size

```js
const offer = me.share(input.files)                  // browsers: File objects; elsewhere fileSources(path)
// the other side, with your address:
const t = await me.files(address)                  // t.files: [{ name, path, size, type }]
const [file] = await t.save(sinks.auto)              // streamed to disk (OPFS), checked block by block
```

Files go peer to peer in 1 MiB blocks that the receiver asks for. The sender reads and hashes each block only when it is asked for, so a 3 GB file is shared at once and never held in memory. The receiver writes each checked block in place (the browser's private disk, a file or folder you pick in Chromium, or a directory in Node). A dropped connection picks up where it stopped. A relayed transfer is paced for the relay and moves to a direct connection when one opens. From a terminal: `npx @sloev/corvax send movie.mkv` and `npx @sloev/corvax get <address> [dir]`.

### Trystero

[Trystero](https://github.com/dmotz/trystero) rooms can signal over CORVAX instead of a relay server ([`@sloev/trystero-corvax`](trystero)):

```js
import { joinRoom } from '@sloev/trystero-corvax'   // npm i @trystero-p2p/core @sloev/trystero-corvax
const room = joinRoom({ appId: 'my-app' }, 'lobby')
```

Members are found by CORVAX presence, and signals travel over the room's own mesh when they can, so rooms keep re-signalling with no anchor at all. Two browsers join in about 0.3 s.

### No anchors? Still works

Every peer does for its connected peers what an anchor does: it keeps their Beacons, passes messages on, stores topic records and shares its anchor list. Two peers with one mutual peer can find each other and connect through it.

Peers remember the anchors and peers they meet (browsers in `localStorage`, nodes on disk) and keep 3 links to peers they know (`Peer.create({ mesh: 3 })`, 0 to turn off), finding more through the peers they are connected to. The network grows with use and heals itself.

Messages find their way across up to 4 connected peers, and `me.send(address, body, { keep: 86400e3 })` keeps a message for up to 7 days: it waits on your device and travels with the peers you meet until it arrives.

With no network service at all, link two peers by hand. The codes are about 1,000 characters: paste them, show them as QR, read them out.

```js
const invite = await alice.link()                // alice → bob: invite.code
const reply = await bob.link(invite.code)        // bob → alice: reply.code
const { channel } = await invite.accept(reply.code)

const text = await alice.envelope(bobAddress, { hi: 1 })   // a sealed message as text, for any medium
await bob.receive(text)                                    // (after alice.learn(await bob.card()))
```

### A node on this device

Apps find a CORVAX node running on the same device (`http://127.0.0.1:4799`) by themselves and use it first: native runtimes by default, browsers with `Peer.create({ local: true })`.

Outside browsers, WebRTC comes from `werift` (an optional dependency); pass your own with `Peer.create({ RTCPeerConnection })`. STUN uses anchors that answer UDP plus `stun:stun.cloudflare.com:3478` (`Peer.create({ stun })`). When no given or cached anchor answers, peers fall back to `https://corvax.sloev.workers.dev/` (`Peer.create({ fallback })`).

## Run a node

**Apps:** [download for Windows, macOS, Linux and Android](https://github.com/sloev/CORVAX/releases/tag/apps). They run a node in the background, and other apps on the device use it automatically ([source](https://github.com/sloev/corvax-native)).

```sh
npx @sloev/corvax node               # becomes an anchor when strangers can reach UDP+TCP 4799
npx @sloev/corvax anchor --public-host IP   # the first anchors of a network
npx @sloev/corvax anchors           # print the anchor book
npx @sloev/corvax send <file|dir>   # offer files; prints the command to fetch them
npx @sloev/corvax get <address> [dir]   # fetch them (resumes if stopped)
```

Running a public anchor? [Add it](https://github.com/sloev/CORVAX/issues/new?template=add-anchor.yml) to [`anchors.txt`](anchors.txt): the issue checks it live, and every release ships the listed anchors that answer at release time (`node scripts/anchors.js check` checks the list by hand).

- **Browsers** opening a node's `/` get the CORVAX website: a landing page, **DOCS** (all the documentation), **APP** (identity, peers, messages, topics, follows, updates) and **STATS** (this anchor and your node).
- **`curl -s http://node:4799/`** gets the plain anchor list.
- **Cloudflare Worker anchor:** `npx wrangler deploy` in this repo (HTTPS only: inboxes, post boxes for offline peers (`cx_hold`), topic storage, Beacons kept for 14 days and mirrored to Mainline via pkarr, and a rate-limited WebSocket relay as a last resort; no UDP, so no DHT routing or STUN). Optional fixed key: `wrangler secret put CORVAX_SEED` (64 hex chars). Check it with `node test/worker-check.js https://corvax.<account>.workers.dev`.
- **HTTPS pages** need an anchor with an HTTPS origin: `cloudflared tunnel --url http://localhost:4799`, then `--web https://…`.
- **A direct connection reveals your IP** to the peer you connect to.

## Test

```sh
npm run build && npm test                     # bundle, then Node incl. Chromium (Playwright)
bun test/runtime-smoke.js; deno run -A test/runtime-smoke.js
node test/live/pkarr.js                       # internet: Mainline compatibility via the pkarr relay
```

[SPEC.md](SPEC.md) is the wire protocol. [PLAN.md](PLAN.md) holds scope and decisions. Logo sizes are in [assets/logo](assets/logo).
