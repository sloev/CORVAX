# Files

Send files of any size from one peer to another: browser to browser, terminal to browser, phone to laptop. Files go
peer to peer over an encrypted WebRTC connection. Only the two signalling messages that open it pass through an anchor.

## In a page

```js
import { Peer, sinks, download } from 'https://cdn.jsdelivr.net/npm/@sloev/corvax@0.1/dist/corvax.min.js'

// sender: offer the files someone picked; the address is the link
const me = await Peer.create()
const offer = me.share(input.files, { onprogress: e => console.log(e.sent, '/', e.total) })
link.textContent = location.href + '#' + me.address

// receiver: connect, look, save
const t = await me.files(address, { onprogress: e => bar.value = e.got / e.total })
console.log(t.files)                       // [{ name, path, size, type, mtime }]
const saved = await t.save(sinks.auto)     // one File per file, written to disk as it arrives
saved.forEach((f, i) => download(f, t.files[i].name))
```

The sender must stay online (keep the tab open) while people download. Several people can download at once; each gets
its own connection.

## Where the bytes go

A sink receives each checked block and writes it at its place in the file. Memory stays at a few MB whatever the size.

| Sink | Where | Resumes after a reload |
|---|---|---|
| `sinks.auto` | `opfs` when the browser has room, else `memory` | with `opfs` |
| `sinks.opfs` | the browser's private file system (all modern browsers); `close()` gives a disk-backed `File` | yes |
| `sinks.pick(file)` | a file the user picks (Chromium); call it from a click | within the session |
| `sinks.folder()` | a folder the user picks (Chromium), keeping relative paths | within the session |
| `sinks.memory` | a `Blob` in memory: small files only | no |
| `toDirectory(dir)` | Node, Bun, Deno (`@sloev/corvax/file-node`): `<name>.part`, renamed when complete | yes |

`sinks.clear()` removes finished files that `opfs` kept (call it once they were saved elsewhere).

## How it works

- **Pull, don't push.** The receiver asks for 1 MiB blocks it lacks, a few at a time. A dropped connection reopens and
  asks for what is still missing. While relayed, it keeps trying for a direct connection and moves over when one opens.
- **Hash on the way out.** The sender reads a block only when asked, hashes it (SHA-256) in the same pass and sends the
  hash after it. Sharing starts at once: there is no pass over a 3 GB file first. The receiver checks every block.
- **Large chunks.** Direct connections carry chunks as large as the connection allows (up to 256 KB) with 2–8 MB
  queued. Relayed connections are paced to about 28 KB/s, under every relay's limit, so prefer direct.
- **Its own connection.** File transfers use the app protocol `cxf`, so a page's own `accept()` never sees them.

The wire format is [SPEC §15](SPEC.md).

## From a terminal

```sh
npx @sloev/corvax send holiday/ movie.mkv     # prints: corvax get <address>
npx @sloev/corvax get <address> ~/Downloads    # resumes if stopped and run again
```

`send` also prints a browser link (the homepage app's FILES view on the public anchor), so a terminal can share with a
phone. With `node-datachannel` installed, transfers use it (much faster than the default `werift`).

## Privacy

Anyone who knows the sender's address can fetch what it offers while it offers it. Use a fresh identity for each share
(the default in `Peer.create()` without a seed). A direct connection shows each side the other's IP address.
