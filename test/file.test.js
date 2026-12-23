// Files of any size (SPEC §15): pulled blocks, hashed on the way out, written in place; resumes, relays, upgrades.
import test from 'node:test'
import assert from 'node:assert/strict'
import { mkdtemp, writeFile, readFile, readdir, stat, truncate } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { node, until } from './helpers.js'
import { Peer } from '../src/peer.js'
import { sinks, BLOCK, safePath } from '../src/file.js'
import { fileSources, fileSource, toDirectory } from '../src/file-node.js'

const RTC = async () => (await import('node-datachannel/polyfill')).RTCPeerConnection
async function pair (t, o = {}) {
  const a = await node({ anchor: 'force', ...o.anchor })
  const RTCPeerConnection = await RTC()
  const mk = () => Peer.create({ anchors: [a.line()], allowPrivate: true, RTCPeerConnection, local: false, fallback: [], relayFor: false })
  const A = await mk(), B = await mk()
  t.after(async () => { await A.close(); await B.close(); await a.close() })
  await A.publish(); await B.publish()
  return { a, A, B }
}
const bytes = n => { const d = new Uint8Array(n); for (let i = 0; i < n; i++) d[i] = (i * 31 + (i >> 12)) & 255; return d }
const same = (x, y) => x.length === y.length && Buffer.compare(Buffer.from(x), Buffer.from(y)) === 0

test('files: several files (one empty, one over 3 blocks) arrive intact, direct', async t => {
  const { A, B } = await pair(t)
  const big = bytes(3 * BLOCK + 777)
  const seen = []
  const s = A.share([new File([big], 'big.bin', { type: 'application/x-test' }), new File([], 'empty'), new File(['hi'], 'h.txt')], { onconnect: e => seen.push(e.from) })
  t.after(() => s.close())
  const r = await B.files(A.address)
  assert.equal(r.kind, 'direct')
  assert.deepEqual(r.files.map(f => [f.name, f.size, f.type]), [['big.bin', big.length, 'application/x-test'], ['empty', 0, ''], ['h.txt', 2, '']])
  assert.deepEqual(seen, [B.address])
  const [x, y, z] = await r.save(sinks.memory)
  assert.ok(same(new Uint8Array(await x.arrayBuffer()), big))
  assert.equal(y.size, 0); assert.equal(await z.text(), 'hi')
  const [only] = await r.save(sinks.memory, { only: [2] })                    // again, just one of them
  assert.equal(await only.text(), 'hi')
  r.close()
})

test('files: a plain accept() never sees file connections, and vice versa', async t => {
  const { A, B } = await pair(t)
  const plain = []
  A.accept(c => plain.push(c))
  const s = A.share([new File(['x'], 'x')])
  t.after(() => s.close())
  const r = await B.files(A.address)
  await r.save(sinks.memory)
  assert.equal(plain.length, 0)
  const { channel } = await B.connect(A.address)
  await until(() => plain.length === 1)
  assert.equal(plain[0].protocol, null)
  channel.close(); r.close()
})

test('files: a dropped connection resumes where it stopped; only missing blocks are fetched again', async t => {
  const { A, B } = await pair(t)
  const big = bytes(12 * BLOCK)
  let asked = 0
  const src = { name: 'r.bin', size: big.length, type: '', mtime: 1, read: async (pos, len) => { asked++; return big.slice(pos, pos + len) } }
  const s = A.share([src])
  t.after(() => s.close())
  const states = []
  const r = await B.files(A.address, { window: 2, onstate: e => states.push(e.connected) })
  let cut = false
  const done = r.save(sinks.memory)
  await until(() => asked >= 5)
  for (const c of B.conns.values()) { cut = true; c.pc.close() }               // the line drops mid-transfer
  assert.ok(cut)
  const [blob] = await done
  assert.ok(same(new Uint8Array(await blob.arrayBuffer()), big))
  assert.ok(states.includes(false) && states.at(-1) === true, 'it reconnected')
  assert.ok(asked <= 12 + 4, `asked ${asked} blocks for 12`)
  r.close()
})

test('files: relayed when no direct path, paced; moves to a direct connection once one opens', async t => {
  const { a, A, B } = await pair(t)
  A.blockDirect.add(B.address); B.blockDirect.add(A.address)
  const big = bytes(2 * BLOCK + 5)
  const s = A.share([new File([big], 'v.bin')], { relayRate: 200e3 })
  t.after(() => s.close())
  const kinds = []
  const r = await B.files(A.address, { timeout: 5000, upgrade: 1500, onstate: e => e.connected && kinds.push(e.kind) })
  assert.equal(r.kind, 'peer')
  const done = r.save(sinks.memory)
  setTimeout(() => { A.blockDirect.clear(); B.blockDirect.clear() }, 500)         // a direct path appears
  const [blob] = await done
  assert.ok(same(new Uint8Array(await blob.arrayBuffer()), big))
  assert.deepEqual(kinds.slice(0, 2), ['peer', 'direct'])
  assert.ok(a.peer.bridges.size <= 1)
  r.close()
})

test('files on disk: a folder is sent, saved with its paths, and a restarted download resumes', async t => {
  const { A, B } = await pair(t)
  const from = await mkdtemp(join(tmpdir(), 'cxf-src-')), to = await mkdtemp(join(tmpdir(), 'cxf-dst-'))
  const dir = join(from, 'album')
  await import('node:fs/promises').then(fs => fs.mkdir(join(dir, 'cd2'), { recursive: true }))
  const big = bytes(5 * BLOCK + 3)
  await writeFile(join(dir, 'a.txt'), 'track one'); await writeFile(join(dir, 'cd2', 'b.bin'), big)
  const list = await fileSources(dir)
  assert.deepEqual(list.map(f => f.path).sort(), ['album/a.txt', 'album/cd2/b.bin'])
  let reads = 0, release
  const gate = new Promise(resolve => { release = resolve })                   // holds the sender at its third block, so the first attempt can't finish
  for (const f of list) { const read = f.read; f.read = async (p, l) => { if (++reads >= 3) await gate; return read(p, l) } }
  const s = A.share(list)
  t.after(() => s.close())
  // first attempt: stopped after a few blocks (as if the receiver quit)
  const r1 = await B.files(A.address, { window: 1 })
  const i = r1.files.findIndex(f => f.name === 'b.bin')
  const first = r1.save(toDirectory(to), { only: [i] }).catch(e => e)
  await until(() => reads >= 3)
  r1.close()
  release()
  assert.equal((await first).code, 'closed')
  const part = join(to, 'album', 'cd2', 'b.bin.part')
  await until(async () => (await stat(part + '.have').catch(() => null))?.size > 0)
  reads = 0
  const r2 = await B.files(A.address)
  const out = await r2.save(toDirectory(to))
  assert.deepEqual(out.map(p => p.slice(to.length + 1)).sort(), ['album/a.txt', 'album/cd2/b.bin'])
  assert.ok(same(await readFile(join(to, 'album', 'cd2', 'b.bin')), big))
  assert.equal(await readFile(join(to, 'album', 'a.txt'), 'utf8'), 'track one')
  assert.deepEqual((await readdir(join(to, 'album', 'cd2'))), ['b.bin'], 'no .part files left')
  assert.ok(reads < 6 + 1, `resumed: ${reads} reads`)
  r2.close()
})

test('files: big offsets (past 4 GB) and a file that changes while shared', async t => {
  const { A, B } = await pair(t)
  const size = 5 * 2 ** 30 + 123                                               // 5 GB, never materialised
  const fill = pos => (Math.floor(pos / BLOCK) * 7) & 255
  const src = { name: 'huge.img', size, type: '', mtime: 2, read: async (pos, len) => new Uint8Array(len).fill(fill(pos)) }
  const dir = await mkdtemp(join(tmpdir(), 'cxf-'))
  const path = join(dir, 'c.txt')
  await writeFile(path, 'before')
  const changing = await fileSource(path)
  const s = A.share([src, changing])
  t.after(() => s.close())
  const r = await B.files(A.address)
  assert.equal(r.files[0].size, size)
  // only the last two blocks: a sink that already "has" all the others
  const n = Math.ceil(size / BLOCK), writes = []
  const [res] = await r.save(() => ({
    have: () => Array.from({ length: n - 2 }, (_, i) => i),
    write: (pos, b) => { writes.push([pos, b.length, b[0]]) },
    close: () => 'done'
  }), { only: [0] })
  assert.equal(res, 'done')
  assert.deepEqual(writes.sort((x, y) => x[0] - y[0]), [[(n - 2) * BLOCK, BLOCK, fill((n - 2) * BLOCK)], [(n - 1) * BLOCK, 123, fill((n - 1) * BLOCK)]])
  await truncate(path, 2)                                                      // the file changes on the sender's disk
  await assert.rejects(r.save(sinks.memory, { only: [1] }), e => e.code === 'sender' && /changed/.test(e.message))
  r.close()
})

test('files: paths in a manifest cannot leave the download folder', () => {
  assert.equal(safePath('../../etc/passwd'), 'etc/passwd')
  assert.equal(safePath('/abs/x'), 'abs/x')
  assert.equal(safePath('a/./b\\c'), 'a/b_c')
  assert.equal(safePath(''), 'file')
})
