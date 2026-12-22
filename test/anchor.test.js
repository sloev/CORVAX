import test from 'node:test'
import assert from 'node:assert/strict'
import { anchors, node, until } from './helpers.js'
import { Peer } from '../src/peer.js'
import { encode, decode } from '../src/bencode.js'
import { random, utf8, str } from '../src/bytes.js'

const rpc = async (n, q, a, t = random(4)) => decode(new Uint8Array(await (await fetch(`http://127.0.0.1:${n.port}/krpc`, { method: 'POST', body: encode({ t, y: 'q', q, a }) })).arrayBuffer()))

test('anchors promote, peers publish, resolve and message across anchors', async t => {
  const [a1, a2, a3] = await anchors(3)
  const peers = []
  t.after(async () => { peers.forEach(p => p.close()); await Promise.all([a1, a2, a3].map(a => a.close())) })

  assert.ok(a1.isAnchor && a2.isAnchor && a3.isAnchor, 'second and third anchors promoted themselves')
  assert.ok(a2.book.get(a1.key)?.verified)

  const A = await Peer.create({ anchors: [a1.line()], allowPrivate: true, RTCPeerConnection: null })
  const B = await Peer.create({ anchors: [a3.line()], allowPrivate: true, RTCPeerConnection: null })
  peers.push(A, B)
  await A.publish({ n: 'alice' })
  await B.publish()
  const rec = await B.resolve(A.address)
  assert.deepEqual(rec.fields.n, ['alice'])

  const got = []
  A.on(m => got.push(m))
  await B.send(A.address, { hi: 1 })
  await B.send(A.address, 'two')
  await until(() => got.length === 2)
  assert.equal(got[0].from, B.address)
  assert.deepEqual(got.map(m => m.body), [{ hi: 1 }, 'two'])
})

test('HTTP: retried POST runs once, acks delete, newer poll ends older, rate limit', async t => {
  const a = await node({ anchor: 'force', rate: { burst: 60, perSecond: 1 } })
  t.after(() => a.close())
  const { identity, sign } = await import('../src/crypto.js')
  const me = await identity()
  const listen = async after => { const ts = Date.now(); return rpc(a, 'cx_listen', { k: me.pub, ts, sig: await sign(me, utf8(`cx-listen:${ts}`)), after }) }

  const tid = random(4)
  await rpc(a, 'cx_send', { to: me.pub, msg: random(200) }, tid)
  await rpc(a, 'cx_send', { to: me.pub, msg: random(200) }, tid)            // same transaction id: answered from cache
  await rpc(a, 'cx_send', { to: me.pub, msg: random(150) })
  let r = await listen(0)
  const [s1, s2] = r.r.msgs.map(m => m.seq)
  assert.ok(r.r.msgs.length === 2 && s1 < s2, 'retried POST stored once')
  r = await listen(s1)
  assert.deepEqual(r.r.msgs.map(m => m.seq), [s2], 'ack deletes the first')

  const older = listen(s2), t0 = Date.now()
  await new Promise(resolve => setTimeout(resolve, 200))
  const newer = listen(s2)
  assert.deepEqual((await older).r.msgs, [], 'older poll ended empty')
  assert.ok(Date.now() - t0 < 5000, 'older poll ended early')
  await rpc(a, 'cx_send', { to: me.pub, msg: random(100) })
  const next = (await newer).r.msgs
  assert.ok(next.length === 1 && next[0].seq > s2, 'newer poll gets the next message')

  const big = await fetch(`http://127.0.0.1:${a.port}/krpc`, { method: 'POST', body: new Uint8Array(100e3) }).then(r => r.ok, () => false)
  assert.equal(big, false, 'oversized body refused')

  let limited = false
  for (let i = 0; i < 12 && !limited; i++) limited = (await rpc(a, 'cx_check', { k: random(32) })).e?.[0] === 202
  assert.ok(limited, 'cx_check is rate limited')
})

test('homepage: tiny shell + app.js for browsers, plain anchor list for everything else', async t => {
  const [a1, a2] = await anchors(2)
  t.after(async () => { await a1.close(); await a2.close() })
  const { LINE_RE, parseLine } = await import('../src/book.js')
  a2.book.add(`corvax-anchor:${'y'.repeat(52)}@8.8.8.8:1;web=https://x.example`)
  const base = `http://127.0.0.1:${a2.port}`

  const page = await fetch(base + '/', { headers: { accept: 'text/html,application/xhtml+xml,*/*;q=0.8' } })
  assert.match(page.headers.get('content-type'), /text\/html/)
  assert.equal(page.headers.get('vary'), 'accept')
  assert.equal(page.headers.get('cache-control'), 'public, max-age=30')
  const html = await page.text()
  assert.ok(html.length < 4096, `shell is ${html.length} bytes`)
  const st = JSON.parse(html.match(/data-stats="([^"]*)"/)[1].replace(/&quot;/g, '"'))
  assert.deepEqual(Object.keys(st).sort(), ['dht', 'messages', 'peers', 'records', 'relays', 'topics'])
  const scripts = [...html.matchAll(/<script[^>]*>/g)].map(m => m[0])
  assert.deepEqual(scripts, ['<script type="module" src="/cx/app.js">'], 'exactly one script: the same-origin app')
  assert.ok(!/src="https?:|<link[^>]+href="https?:/i.test(html), 'no external requests (plain links are fine)')
  assert.ok(html.indexOf('/cx/app.js') < html.indexOf('<pre id="anchors">'), 'anchor list comes after the script tag')
  assert.ok(html.match(LINE_RE).every(l => parseLine(l)), 'everything that greps as an anchor line is valid')

  const app = await fetch(base + '/cx/app.js')
  assert.match(app.headers.get('content-type'), /javascript/)
  const js = await app.text()
  assert.match(js, /const LOGO = '\/logo\.gif'/, 'animated logo served from the same origin')
  assert.ok(!/https?:\/\/(?!github\.com|cdn\.jsdelivr\.net\/npm\/@sloev\/)/.test(js.replace(/\$\{node\.origin\}/g, '')), 'app makes no external requests (the CDN URL is shown, never loaded)')
  assert.match((await fetch(base + '/og.png')).headers.get('content-type'), /image\/png/, 'social preview image')
  assert.match(html, /og:image" content="http:\/\/[^"]+\/og\.png"/)
  assert.equal((await fetch(base + '/logo')).status, 404, '/logo endpoint removed')
  assert.equal((await fetch(base + '/demo')).status, 404, '/demo endpoint removed (the homepage is the demo)')

  for (const accept of ['*/*', undefined]) {
    const res = await fetch(base + '/', { headers: accept ? { accept } : {} })
    assert.match(res.headers.get('content-type'), /text\/plain/)
    const lines = (await res.text()).trim().split('\n')
    assert.equal(lines[0], a2.line())
    assert.ok(lines.every(l => parseLine(l)), 'plain text is nothing but anchor lines')
    assert.equal(lines.filter(l => l.startsWith(`corvax-anchor:${a2.key}@`)).length, 1, 'own line exactly once')
  }
  const p = await Peer.create({ anchors: [], fallback: [], allowPrivate: true, RTCPeerConnection: null })
  t.after(() => p.close())
  assert.ok(p.addAnchors(html) >= 2, 'the HTML shell is also a valid anchor source')
  const ico = await fetch(base + '/favicon.ico')
  assert.equal(ico.headers.get('content-type'), 'image/x-icon')
  const logo = await fetch(base + '/logo.gif')
  assert.equal(logo.headers.get('content-type'), 'image/gif')
  assert.match(logo.headers.get('cache-control'), /immutable/)
  assert.equal(Buffer.from(await logo.arrayBuffer()).subarray(0, 3).toString(), 'GIF')
})

test('one peer protocol: a non-anchor native peer serves storage the same way; losing one inbox anchor loses nothing', async t => {
  const [a1, a2] = await anchors(2)
  const local = await node({ anchor: 'off', anchors: [a1.line()] })                 // not publicly reachable
  t.after(async () => { await local.close(); await a1.close().catch(() => {}); await a2.close().catch(() => {}) })
  assert.equal(local.isAnchor, false)
  const { identity } = await import('../src/crypto.js'), { makeRecord, topicId } = await import('../src/topic.js')
  const hi = await rpc(local, 'cx_hi', { n: random(16) })
  assert.equal(hi.r.st, 1, 'advertises storage like any peer')
  const id = await identity(), t1 = await topicId('uniform')
  const put = await rpc(local, 'cx_tpub', { r: [await makeRecord(id, t1, 1, Date.now() + 600e3)] })
  assert.equal(str(put.r.ok[0]), 'ok')
  assert.equal((await rpc(local, 'cx_tfind', { t: [t1] })).r.r.length, 1)

  // a peer whose inboxes are on two anchors keeps receiving when one of them goes down
  const A = await Peer.create({ anchors: [a1.line(), a2.line()], allowPrivate: true, RTCPeerConnection: null })
  const B = await Peer.create({ anchors: [a1.line(), a2.line()], allowPrivate: true, RTCPeerConnection: null })
  t.after(() => { A.close(); B.close() })
  assert.equal(A.inboxes.length, 2)
  await A.publish()
  const got = []
  A.on(m => got.push(m.body))
  await (A.inboxes[0].entry.key === a1.key ? a1 : a2).close()                       // its first inbox anchor disappears
  await B.send(A.address, 'still here')
  await until(() => got.includes('still here'), 10000)
})

test('a stale anchor cache does not starve bootstrap', async t => {
  const a = await node({ anchor: 'force' })
  t.after(() => a.close())
  const { z32: enc } = await import('../src/bytes.js')
  const dead = Array.from({ length: 40 }, (_, i) => `corvax-anchor:${enc(random(32))}@127.0.0.1:${1000 + i}`).join('\n')
  const p = await Peer.create({ anchors: [a.line()], allowPrivate: true, RTCPeerConnection: null, platform: { loadCache: () => dead } })
  t.after(() => p.close())
  assert.equal(p.inboxes[0]?.entry.key, a.key)
})

test('local node: apps on this device find the node by themselves and use it (no anchor list needed)', async t => {
  const n = await node({ anchor: 'off' })                                 // an ordinary node, not an anchor
  const local = `http://127.0.0.1:${n.port}`
  const a = await Peer.create({ local, fallback: [] }), b = await Peer.create({ local, fallback: [] })
  t.after(async () => { await a.close(); await b.close(); await n.close() })
  assert.equal(a.inboxes[0]?.url, local, 'the local node is the first inbox')
  await b.publish()
  const got = new Promise(resolve => b.on(({ from, body }) => resolve([from, body])))
  await a.send(b.address, { hi: 'local' })
  assert.deepEqual(await got, [a.address, { hi: 'local' }])
  assert.equal(a.anchors().includes('127.0.0.1'), false, 'the local entry is never shared')
})

test('post boxes (cx_hold): kept for an offline recipient until acked or exp, persisted through a restart', async t => {
  const a = await node({ anchor: 'force' })
  t.after(() => a.close())
  const { identity, sign } = await import('../src/crypto.js')
  const { Inboxes } = await import('../src/inbox.js')
  const me = await identity()
  const listen = async after => { const ts = Date.now(); return rpc(a, 'cx_listen', { k: me.pub, ts, v: 2, sig: await sign(me, utf8(`cx-listen:${ts}:${after}:${a.key}`)), after, w: 1 }) }

  const msg = random(300)
  assert.deepEqual((await rpc(a, 'cx_hold', { to: me.pub, msg, exp: Date.now() + 86400e3 })).r.held, 1)
  assert.deepEqual((await rpc(a, 'cx_hold', { to: me.pub, msg, exp: Date.now() + 86400e3 })).r.held, 1, 'a repeat is a no-op')
  assert.equal((await rpc(a, 'cx_hold', { to: me.pub, msg: random(10), exp: Date.now() + 30 * 86400e3 })).e?.[0], 203, 'exp beyond 7 days refused')
  await rpc(a, 'cx_send', { to: me.pub, msg: random(50) })
  let r = await listen(0)
  assert.equal(r.r.msgs.length, 2, 'held and inbox messages come out together')
  assert.deepEqual(r.r.msgs[0].msg, msg, 'the held one first (older)')
  r = await listen(r.r.msgs[0].seq)
  assert.equal(r.r.msgs.length, 1, 'ack deletes the held message')

  // persistence hooks (the Worker keeps held messages in SQLite)
  const rows = new Map()
  const persist = { add: (k, h, seq, exp, m) => rows.set(k + h, { k, h, seq, exp, msg: m }), drop: (k, upTo) => { for (const [id, x] of rows) if (x.k === k && x.seq <= upTo) rows.delete(id) }, expire: now => { for (const [id, x] of rows) if (x.exp <= now) rows.delete(id) } }
  const box = new Inboxes({ persist })
  await box.hold(me.pub, msg, Date.now() + 60e3)
  await box.hold(me.pub, random(20), Date.now() + 5)
  await new Promise(resolve => setTimeout(resolve, 20))
  box.sweep()
  assert.equal(rows.size, 1, 'expired held messages are dropped')
  const restarted = new Inboxes({ persist }); restarted.load([...rows.values()])
  const got = await restarted.listen(me.pub, 0, null, 1)
  assert.deepEqual(got.map(m => m.msg), [msg], 'a restarted anchor still has it')
  await restarted.listen(me.pub, got[0].seq, AbortSignal.abort(), 1)
  assert.equal(rows.size, 0, 'acked: deleted from storage too')
})

test('post boxes: only a bound (v2) listen gets or deletes held post; each sender has a daily quota', async () => {
  const { Inboxes, HOLD_SENDER } = await import('../src/inbox.js')
  const ib = new Inboxes(), k = random(32), exp = Date.now() + 3600e3
  assert.equal(await ib.hold(k, random(20), exp, 'a'), true)
  const old = await ib.listen(k, Date.now() + 1e9, null, 1000, { held: false })   // replayed unbound signature, huge ack
  assert.equal(old.length, 0, 'an old-style listen sees no held post')
  assert.equal((await ib.listen(k, 0, null, 1000)).length, 1, 'and could not delete it')
  for (let i = 0; i < HOLD_SENDER.msgs; i++) await ib.hold(random(32), random(10), exp, 'b')
  assert.equal(await ib.hold(random(32), random(10), exp, 'b'), false, 'quota used up')
  assert.equal(await ib.hold(random(32), random(10), exp, 'c'), true, 'other senders unaffected')
})
