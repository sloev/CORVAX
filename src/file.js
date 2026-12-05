// Files of any size, peer to peer (SPEC §15). The receiver pulls 1 MiB blocks over a connection of its own (app
// protocol "cxf"); the sender reads each block only when it is asked for, hashes it on the way out (SHA-256) and
// streams it in chunks as large as the connection takes. The receiver checks every block and hands it to a sink
// that writes it where it belongs, so neither side ever holds more than a few blocks in memory: 3 GB or 300 GB alike.
//
//   const s = me.share(files)                          // File objects (browsers) or fileSource(path) (Node)
//   const t = await me.files(address)                // t.files: what is offered
//   const [blob] = await t.save(sinks.memory)          // or sinks.opfs, sinks.pick(file), sinks.folder(), Node's sinks
//
// Pulling (not pushing) makes the rest simple: the receiver asks for what it is missing, so a dropped connection
// resumes where it stopped, a relayed transfer moves to a direct connection as soon as one opens, and the relay is
// paced by what is asked for. No byte of a file goes through an anchor's inbox: only the two signalling messages do.
import { sha256 } from './crypto.js'
import { utf8, hex, equal, fail, sleep, bytesOf, toWire } from './bytes.js'

export const PROTOCOL = 'cxf'
export const BLOCK = 1 << 20                         // 1 MiB: the unit of asking, hashing, checking and writing
const DATA = 1, HASH = 2, HEAD = 11                  // binary frames: type 1 ‖ file u16 ‖ block u32 ‖ offset u32 ‖ bytes
const HIGH = 8 << 20, LOW = 2 << 20                  // keep 2–8 MB queued on a direct channel
const RELAY_CHUNK = 16000                            // a relayed frame carries ≤ 16 KB
const RELAY_RATE = 28e3                              // bytes/s through a relay: under every relay's limit (256 kbit/s, bursts 2×)
const MAX_FILES = 10000

const blocks = size => Math.ceil(size / BLOCK)
const isRelayed = ch => typeof ch.bufferedAmount !== 'number'
const tidy = s => String(s ?? '').replace(/[\u0000-\u001f\\]/g, '_').slice(0, 1024)
// a relative path inside the download: no absolute paths, no "..", no empty parts
export const safePath = p => tidy(p).split('/').filter(x => x && x !== '.' && x !== '..').join('/') || 'file'

// ---- sources ------------------------------------------------------------------------------------
// A source is { name, size, type, mtime, path?, read(pos, len) → bytes }. Browser File objects become one here;
// Node paths become one with fileSource() in file-node.js.
export function source (f) {
  if (typeof f.read === 'function') return f
  if (typeof f?.slice !== 'function' || !Number.isSafeInteger(f.size)) throw fail('bad-file', 'not a file')
  return {
    name: f.name || 'file', size: f.size, type: f.type || '', mtime: f.lastModified || 0,
    path: f.webkitRelativePath || f.path || f.name || 'file',
    read: async (pos, len) => new Uint8Array(await f.slice(pos, pos + len).arrayBuffer())
  }
}

// chunk size for a channel: what the connection takes (≤ 256 KB), 64 KB when it doesn't say; ≤ 16 KB relayed
function chunkFor (ch, pc) {
  if (isRelayed(ch)) return RELAY_CHUNK - HEAD - 1
  const m = pc?.sctp?.maxMessageSize
  return Math.max(16384, Math.min(Number.isFinite(m) && m > 0 ? m : 65536, 262144)) - HEAD
}

// wait until a direct channel has room (bufferedamountlow, or a short poll where the event is missing)
async function room (ch) {
  while (ch.readyState === 'open' && ch.bufferedAmount > HIGH) {
    await new Promise(resolve => {
      const t = setTimeout(done, 30)
      function done () { clearTimeout(t); ch.removeEventListener?.('bufferedamountlow', done); resolve() }
      try { ch.bufferedAmountLowThreshold = LOW; ch.addEventListener?.('bufferedamountlow', done) } catch {}
    })
  }
}

const header = (type, f, b, off, len) => {
  const out = new Uint8Array(HEAD + len), v = new DataView(out.buffer)
  out[0] = type; v.setUint16(1, f); v.setUint32(3, b); v.setUint32(7, off)
  return out
}

// ---- sender -------------------------------------------------------------------------------------
// Offer files to whoever connects with protocol "cxf". Each receiver gets its own connection and asks for blocks.
export function share (peer, files, { onconnect, onprogress, onclose, relayRate = RELAY_RATE } = {}) {
  const list = [...files].map(source)
  if (list.length > MAX_FILES) throw fail('too-many', `at most ${MAX_FILES} files`)
  const manifest = JSON.stringify({ t: 'm', v: 1, files: list.map(f => ({ name: tidy(f.name), path: safePath(f.path || f.name), size: f.size, type: tidy(f.type).slice(0, 200), mtime: f.mtime || 0 })) })
  const live = new Set()
  let closed = false
  const off = peer.accept(({ from, channel: ch, pc, kind }) => {
    if (closed) return ch.close?.()
    const r = { from, kind, sent: 0, total: list.reduce((n, f) => n + f.size, 0), ch, pc }
    live.add(r)
    const queue = [], chunk = chunkFor(ch, pc)
    let pumping = false, bucket = 0, last = Date.now()
    const pace = async n => {                                     // relayed: a token bucket at relayRate
      for (;;) {
        const now = Date.now()
        bucket = Math.min(relayRate, bucket + (now - last) / 1000 * relayRate); last = now
        if (bucket >= n) { bucket -= n; return }
        await sleep(Math.ceil((n - bucket) / relayRate * 1000))
      }
    }
    const send = d => ch.send(typeof d === 'string' ? d : toWire(d))
    async function pump () {
      if (pumping) return
      pumping = true
      try {
        let ahead = null                                          // read the next block while this one goes out
        const read = ([f, b]) => list[f].read(b * BLOCK, Math.min(BLOCK, list[f].size - b * BLOCK))
        while (queue.length && ch.readyState === 'open') {
          const job = queue.shift(), [f, b] = job
          const data = await (ahead?.job === job ? ahead.p : read(job))
          ahead = queue.length ? { job: queue[0], p: read(queue[0]) } : null
          ahead?.p.catch(() => {})
          const hash = sha256(data)                               // hash on the way out: no extra pass over the file
          for (let o = 0; o < data.length || o === 0; o += chunk) {
            const part = data.subarray(o, o + chunk), frame = header(DATA, f, b, o, part.length)
            frame.set(part, HEAD)
            if (isRelayed(ch)) await pace(frame.length); else await room(ch)
            if (ch.readyState !== 'open') return
            send(frame)
            r.sent += part.length
            if (!data.length) break
          }
          const h = header(HASH, f, b, 0, 32)
          h.set(await hash, HEAD)
          send(h)
          onprogress?.({ from, kind, sent: r.sent, total: r.total })
        }
      } catch (e) {
        try { send(JSON.stringify({ t: 'e', msg: String(e?.message || e).slice(0, 200) })) } catch {}   // e.g. the file changed on disk
      } finally { pumping = false }
    }
    ch.onmessage = e => {
      if (typeof e.data !== 'string') return
      let m
      try { m = JSON.parse(e.data) } catch { return }
      if (m.t === 'w' && Number.isSafeInteger(m.f) && list[m.f] && Array.isArray(m.b)) {
        const n = blocks(list[m.f].size) || 1
        for (const b of m.b.slice(0, 64)) if (Number.isSafeInteger(b) && b >= 0 && b < n && queue.length < 256) queue.push([m.f, b])
        pump()
      } else if (m.t === 'x') queue.length = 0
      else if (m.t === 'hi') hello()
    }
    const gone = () => { if (!live.delete(r)) return; queue.length = 0; onclose?.({ from, kind, sent: r.sent }) }
    ch.onclose = gone
    function hello () { try { send(manifest) } catch { gone() } }
    if (ch.readyState === 'open') hello(); else ch.onopen = hello
    onconnect?.({ from, kind, total: r.total })
  }, { protocol: PROTOCOL })
  return {
    files: list,
    get receivers () { return [...live].map(({ from, kind, sent, total }) => ({ from, kind, sent, total })) },
    close () {
      closed = true; off()
      for (const r of live) { try { r.pc ? r.pc.close() : r.ch.close() } catch {} r.ch.onclose?.() }
    }
  }
}

// ---- receiver -----------------------------------------------------------------------------------
// Connect to a sender and read its manifest. Then save(sinkFor) fetches the files (all, or { only: [indexes] }).
// A dropped connection is reopened and the transfer continues; a relayed one moves to a direct connection when it can.
export async function receive (peer, address, { timeout = 15000, onprogress, onstate, window: win, patience = 120e3, upgrade = 30e3 } = {}) {
  let link = null, files = null, ended = false, job = null
  const state = s => onstate?.(s)

  async function open (o = {}) {
    const r = await peer.connect(address, { protocol: PROTOCOL, timeout, ...o })
    const ch = r.channel, l = { ch, pc: r.pc, kind: r.kind, via: r.via }
    l.manifest = new Promise((resolve, reject) => {
      const t = setTimeout(() => reject(fail('no-manifest', 'the sender did not offer any files')), timeout)
      l.onText = m => { if (m.t === 'm') { clearTimeout(t); resolve(m) } }
    })
    ch.onmessage = e => {
      if (typeof e.data === 'string') {
        let m
        try { m = JSON.parse(e.data) } catch { return }
        if (m.t === 'e') job?.fail(fail('sender', m.msg || 'the sender stopped'))
        return l.onText?.(m)
      }
      const d = bytesOf(e.data)
      if (d) job?.frame(d, l)
    }
    ch.onclose = () => { if (link === l) { link = null; job?.lost() } }
    try { ch.send(JSON.stringify({ t: 'hi' })) } catch {}             // the sender also offers on open; asking covers a race
    const m = await l.manifest.catch(e => { drop(l); throw e })
    if (!Array.isArray(m.files) || m.files.length > MAX_FILES) { drop(l); throw fail('bad-manifest', 'bad file list') }
    const list = m.files.map(f => ({ name: tidy(f.name) || 'file', path: safePath(f.path || f.name), size: f.size, type: tidy(f.type).slice(0, 200), mtime: Number(f.mtime) || 0 }))
    if (list.some(f => !Number.isSafeInteger(f.size) || f.size < 0)) { drop(l); throw fail('bad-manifest', 'bad file size') }
    if (files && JSON.stringify(files) !== JSON.stringify(list)) { drop(l); throw fail('changed', 'the sender now offers other files') }
    files ||= list
    return l
  }
  const drop = l => { try { l.pc ? l.pc.close() : l.ch.close() } catch {} }
  function use (l) {
    if (link && link !== l) { const old = link; link = null; drop(old) }
    link = l
    state({ connected: true, kind: l.kind, via: l.via })
    job?.resume()
  }

  // relayed: keep trying for a direct connection; when one opens, the transfer moves over (it asks for what's missing)
  let upgrading = null
  const tryDirect = () => {
    if (upgrading || ended || !link || link.kind === 'direct' || !upgrade) return
    upgrading = setTimeout(async () => {
      const l = await open({ relay: 'never', timeout: 10000 }).catch(() => null)
      upgrading = null
      if (ended) return l && drop(l)
      if (l) use(l); else tryDirect()
    }, upgrade)
    upgrading.unref?.()
  }

  // lost: reopen with backoff until `patience` runs out
  let reconnecting = null
  function reconnect () {
    if (ended || reconnecting) return
    state({ connected: false })
    reconnecting = (async () => {
      const until = Date.now() + patience
      for (let wait = 1000; !ended && Date.now() < until; wait = Math.min(wait * 2, 15e3)) {
        const l = await open().catch(() => null)
        if (l) { reconnecting = null; use(l); tryDirect(); return }
        await sleep(wait)
      }
      reconnecting = null
      job?.fail(fail('gone', 'the sender is gone'))
    })()
  }

  use(await open())
  tryDirect()

  return {
    address,
    get files () { return files },
    get kind () { return link?.kind },
    // sinkFor(file, index) → sink { write(pos, bytes), close() → result, have?() → [done block indexes], done?(b) }
    async save (sinkFor, { only } = {}) {
      if (job) throw fail('busy', 'already saving')
      const pick = (only ?? files.map((_, i) => i)).filter(i => files[i])
      const sinks = []
      for (const i of pick) sinks[i] = await sinkFor(files[i], i, address)
      return new Promise((resolve, reject) => {
        const total = pick.reduce((n, i) => n + files[i].size, 0)
        const todo = []                                           // [f, b] still missing, in order
        let got = 0, t0 = Date.now(), failed = false, closed = 0
        for (const i of pick) {
          const have = new Set(sinks[i].have?.() || [])
          for (let b = 0; b < (blocks(files[i].size) || 1); b++) {
            if (have.has(b)) got += Math.min(BLOCK, files[i].size - b * BLOCK); else todo.push([i, b])
          }
        }
        const left = new Map(pick.map(i => [i, todo.filter(([f]) => f === i).length]))
        const flight = new Map()                                  // "f:b" -> { f, b, buf, got, hash, link }
        let writing = Promise.resolve(), bad = 0
        const progress = () => onprogress?.({ got, total, rate: got / Math.max(1, (Date.now() - t0) / 1000), kind: link?.kind })
        const finish = async i => {
          await writing
          try { sinks[i].result = await sinks[i].close() } catch (e) { return job.fail(e) }
          if (++closed === pick.length && !failed) { job = null; resolve(pick.map(i => sinks[i].result)) }
        }
        const ask = () => {
          if (!link || failed) return
          const w = win ?? (link.kind === 'direct' ? 8 : 2), want = new Map()
          while (flight.size < w && todo.length) {
            const [f, b] = todo.shift()
            flight.set(`${f}:${b}`, { f, b, buf: new Uint8Array(Math.min(BLOCK, files[f].size - b * BLOCK)), got: 0, hash: null, link });
            (want.get(f) || want.set(f, []).get(f)).push(b)
          }
          for (const [f, b] of want) try { link.ch.send(JSON.stringify({ t: 'w', f, b })) } catch {}
        }
        const done = async x => {
          flight.delete(`${x.f}:${x.b}`)
          if (!equal(new Uint8Array(await sha256(x.buf)), x.hash)) {   // corrupt: ask again (a few times)
            if (++bad > 8) return job.fail(fail('corrupt', 'blocks keep failing their hash'))
            todo.unshift([x.f, x.b]); return ask()
          }
          const sink = sinks[x.f], pos = x.b * BLOCK
          writing = writing.then(async () => { await sink.write(pos, x.buf); await sink.done?.(x.b) })
          writing.catch(e => job.fail(e))
          got += x.buf.length
          progress()
          ask()
          left.set(x.f, left.get(x.f) - 1)
          if (left.get(x.f) === 0) finish(x.f)
        }
        job = {
          frame (d, l) {
            if (d.length < HEAD) return
            const v = new DataView(d.buffer, d.byteOffset, d.length), f = v.getUint16(1), b = v.getUint32(3), off = v.getUint32(7)
            const x = flight.get(`${f}:${b}`)
            if (!x || x.link !== l) return
            const body = d.subarray(HEAD)
            if (d[0] === DATA) {
              if (off + body.length > x.buf.length) return
              x.buf.set(body, off); x.got += body.length
            } else if (d[0] === HASH && body.length === 32) x.hash = body.slice()
            if (x.hash && x.got >= x.buf.length && !x.done) { x.done = true; done(x) }
          },
          lost () {                                               // blocks in flight on the old link are asked for again
            for (const x of [...flight.values()].sort((p, q) => q.f - p.f || q.b - p.b)) todo.unshift([x.f, x.b])
            flight.clear()
            reconnect()
          },
          resume () {
            for (const x of [...flight.values()].filter(x => x.link !== link).sort((p, q) => q.f - p.f || q.b - p.b)) { flight.delete(`${x.f}:${x.b}`); todo.unshift([x.f, x.b]) }
            ask()
          },
          fail (e) {
            if (failed) return
            failed = true; job = null
            for (const i of pick) sinks[i].abort?.()
            reject(e)
          }
        }
        progress()
        for (const i of pick) if (left.get(i) === 0) finish(i)
        ask()
      })
    },
    close () {
      ended = true; clearTimeout(upgrading)
      job?.fail(fail('closed', 'closed'))
      if (link) { try { link.ch.send(JSON.stringify({ t: 'x' })) } catch {} drop(link) }
      link = null
    }
  }
}

// ---- sinks --------------------------------------------------------------------------------------
// Where blocks go. sinkFor(file, index, address) → { write(pos, bytes), close() → result, have?(), done?(b), abort?() }
const key = async (address, f) => hex(await sha256(utf8(`${address}\n${f.path}\n${f.size}\n${f.mtime}`))).slice(0, 24)

export const sinks = {
  // In memory, then a Blob: fine for small files; prefer opfs/pick/folder for large ones.
  memory (f) {
    const parts = new Map()
    return {
      write: (pos, bytes) => { parts.set(pos, bytes) },
      close: () => new Blob([...parts].sort((a, b) => a[0] - b[0]).map(p => p[1]), { type: f.type || 'application/octet-stream' })
    }
  },

  // The browser's private file system (all modern browsers), written by a worker with a sync access handle.
  // Resumes after a reload: finished blocks are kept in a side file. close() → File (on disk, not in memory).
  async opfs (f, i, address = '') {
    const root = await navigator.storage.getDirectory(), dir = await root.getDirectoryHandle('corvax-files', { create: true })
    const name = await key(address, f), w = opfsWorker()
    const call = (op, a = {}, transfer = []) => new Promise((resolve, reject) => {
      const id = Math.random()
      w.pending.set(id, { resolve, reject })
      w.worker.postMessage({ id, op, name, ...a }, transfer)
    })
    const have = await call('open')
    return {
      have: () => have,
      write: (pos, bytes) => { const copy = bytes.slice(); return call('write', { pos, data: copy.buffer }, [copy.buffer]) },
      done: b => call('done', { b, n: blocks(f.size) || 1 }),
      async close () {
        await call('close')
        const file = await (await dir.getFileHandle(name)).getFile()
        return new File([file], f.name, { type: f.type || 'application/octet-stream' })
      },
      abort: () => call('flush').catch(() => {})
    }
  },
  // Remove what opfs() kept: finished files (they were handed over), and with all: true unfinished ones too.
  async clear ({ all = false } = {}) {
    try {
      const d = await (await navigator.storage.getDirectory()).getDirectoryHandle('corvax-files', { create: true }), names = []
      for await (const n of d.keys()) names.push(n)
      for (const n of names) if (all || (!n.endsWith('.have') && !names.includes(n + '.have'))) await d.removeEntry(n).catch(() => {})
    } catch {}
  },

  // A file the user chooses (Chromium: showSaveFilePicker). Call it from a click; blocks are written in place.
  async pick (f) {
    const h = await globalThis.showSaveFilePicker({ suggestedName: f.name })
    return writable(await h.createWritable(), h)
  },
  // A folder the user chooses (Chromium: showDirectoryPicker), for many files; keeps their relative paths.
  async folder () {
    const top = await globalThis.showDirectoryPicker({ mode: 'readwrite' })
    return async f => {
      const parts = safePath(f.path).split('/'), name = parts.pop()
      let d = top
      for (const p of parts) d = await d.getDirectoryHandle(p, { create: true })
      const h = await d.getFileHandle(name, { create: true })
      return writable(await h.createWritable(), h)
    }
  },
  // The best this browser has: opfs when there is room for it, else memory.
  async auto (f, i, address) {
    try {
      const { quota = 0, usage = 0 } = await navigator.storage.estimate()
      if (typeof Worker === 'function' && quota - usage > f.size * 1.1 + (64 << 20)) return await sinks.opfs(f, i, address)
    } catch {}
    return sinks.memory(f)
  }
}

function writable (w, h) {
  return {
    write: (pos, bytes) => w.write({ type: 'write', position: pos, data: bytes }),
    close: async () => { await w.close(); return h.getFile() },
    abort: () => w.abort?.().catch?.(() => {})
  }
}

// The OPFS writer: one shared worker (from a blob, so it works from a CDN), sync access handles by name.
let shared = null
function opfsWorker () {
  if (shared) return shared
  const code = `
const open = new Map()
const dirP = navigator.storage.getDirectory().then(r => r.getDirectoryHandle('corvax-files', { create: true }))
async function get (name) {
  if (open.has(name)) return open.get(name)
  const d = await dirP
  const fh = await (await d.getFileHandle(name, { create: true })).createSyncAccessHandle()
  let have = new Uint8Array(0)
  try { const s = await (await (await d.getFileHandle(name + '.have')).getFile()).arrayBuffer(); have = new Uint8Array(s) } catch {}
  const hh = await (await d.getFileHandle(name + '.have', { create: true })).createSyncAccessHandle()
  const o = { fh, hh, have, n: 0 }
  open.set(name, o)
  return o
}
onmessage = async ({ data: m }) => {
  try {
    let r = null
    if (m.op === 'open') { const o = await get(m.name); r = []; for (let b = 0; b < o.have.length * 8; b++) if (o.have[b >> 3] & (1 << (b & 7))) r.push(b) }
    else {
      const o = await get(m.name)
      if (m.op === 'write') o.fh.write(new Uint8Array(m.data), { at: m.pos })
      else if (m.op === 'done') {
        if (o.have.length < Math.ceil(m.n / 8)) { const x = new Uint8Array(Math.ceil(m.n / 8)); x.set(o.have); o.have = x }
        o.have[m.b >> 3] |= 1 << (m.b & 7)
        if (++o.n % 16 === 0) { o.fh.flush(); o.hh.write(o.have, { at: 0 }); o.hh.flush() }
      } else if (m.op === 'flush' || m.op === 'close') {
        o.fh.flush(); o.hh.write(o.have, { at: 0 }); o.hh.flush()
        if (m.op === 'close') { o.fh.close(); o.hh.close(); open.delete(m.name); const d = await dirP; await d.removeEntry(m.name + '.have').catch(() => {}) }
      }
    }
    postMessage({ id: m.id, r })
  } catch (e) { postMessage({ id: m.id, e: String(e && e.message || e) }) }
}`
  const worker = new Worker(URL.createObjectURL(new Blob([code], { type: 'text/javascript' })))
  shared = { worker, pending: new Map() }
  worker.onmessage = ({ data }) => {
    const p = shared.pending.get(data.id)
    if (!p) return
    shared.pending.delete(data.id)
    data.e ? p.reject(new Error(data.e)) : p.resolve(data.r)
  }
  return shared
}

// Save a Blob/File as a download (browsers).
export function download (blob, name) {
  const a = Object.assign(document.createElement('a'), { href: URL.createObjectURL(blob), download: name })
  document.body.append(a); a.click(); a.remove()
  setTimeout(() => URL.revokeObjectURL(a.href), 60e3)
}

