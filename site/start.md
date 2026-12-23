# Getting started

## Browsers

No build step:

```html
<script type="module">
  import { Peer } from 'https://cdn.jsdelivr.net/npm/@sloev/corvax@0.1/dist/corvax.min.js'
</script>
```

## Node, Bun, Deno and bundlers

```sh
npm i @sloev/corvax   # then: import { Peer } from '@sloev/corvax'   (Deno: 'npm:@sloev/corvax')
```

Outside browsers, WebRTC comes from `werift` (an optional dependency); pass your own with
`Peer.create({ RTCPeerConnection })`.

## Your first peer

```js
const me = await Peer.create()                 // bootstraps from known anchors
await me.publish()                             // make your address resolvable
me.accept(({ from, channel }) => channel.onmessage = e => console.log(from, e.data))
const { channel } = await me.connect('<address>')
channel.send('hello')
```

## Messages without a connection

```js
me.on(m => console.log(m.from, m.body))
await me.send('<address>', { hi: 1 })                        // sealed, through the recipient's inbox anchors
await me.send('<address>', { later: 1 }, { keep: 86400e3 })  // kept up to 7 days: arrives when they're back
```

## Topics

```js
const chess = await me.topic('chess')
await chess.publish()                          // presence: a 10-minute lease, renewed automatically
chess.subscribe({ presence: e => {}, message: m => {} })
await chess.search()                           // [{ address, presence: 'recent', expires }]
await chess.broadcast({ move: 'e4' })          // ≤ 1 KB, best-effort, never stored
```

## Helpers

A whole page with a live visitor counter (open it in two tabs):

```html
<p><b id="count">…</b> people here now</p>

<script type="module">
  import { presence } from 'https://cdn.jsdelivr.net/npm/@sloev/corvax@0.1/dist/corvax.min.js'
  presence(n => count.textContent = n)
</script>
```

And a chat room: `const chat = await room('my-chat', (body, from) => …)`, then `chat.send({ text: 'hi' })`.

## Trystero

[Trystero](https://github.com/dmotz/trystero) rooms can signal over CORVAX instead of a relay server:

```js
import { joinRoom } from '@sloev/trystero-corvax'   // npm i @trystero-p2p/core @sloev/trystero-corvax
const room = joinRoom({ appId: 'my-app' }, 'lobby')
```

## Versions

Every release is `0.1.N` on npm; `@sloev/corvax@0.1` follows them, pin with `@sloev/corvax@0.1.N`.
The Rust crates are [`corvax`](https://crates.io/crates/corvax) and, for QUIC and rooms, [`corvax-iroh`](https://crates.io/crates/corvax-iroh).
What changed in them: the [changelog](https://github.com/sloev/CORVAX/blob/main/rust/CHANGELOG.md).
