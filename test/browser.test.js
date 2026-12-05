// Browsers via Playwright. Runs Chromium here; CI also runs Firefox and WebKit (BROWSERS=chromium,firefox,webkit).
import test from 'node:test'
import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import { node, until } from './helpers.js'
import { Peer } from '../src/peer.js'

let playwright
try { playwright = createRequire(import.meta.url)('playwright') } catch {}
const browsers = (process.env.BROWSERS || 'chromium').split(',')

for (const name of browsers) {
  test(`browser (${name}): direct, through a third browser, and Node ↔ browser`, { skip: !playwright && 'playwright not installed' }, async t => {
    const a = await node({ anchor: 'force' })
    const browser = await playwright[name].launch()
    t.after(async () => { await browser.close(); await a.close().catch(() => {}) })
    const origin = `http://127.0.0.1:${a.port}`

    // each page gets its own context (own storage, own identity)
    const open = async () => {
      const page = await (await browser.newContext()).newPage()
      page.on('pageerror', e => console.error(name, e.message))
      await page.goto(origin + '/')
      const address = await page.evaluate(async () => {
        const { Peer } = await import('/cx/index.js')
        const me = window.me = await Peer.create({ allowPrivate: true })
        window.inbox = []
        me.accept(({ from, channel, kind }) => {
          window.inbox.push({ from, kind })
          channel.onmessage = e => channel.send('pong:' + e.data)
        })
        await me.publish()
        return me.address
      })
      return { page, address }
    }
    const connect = (page, to) => page.evaluate(async to => {
      const { channel, kind, via } = await window.me.connect(to, { timeout: 8000 })
      const reply = new Promise(resolve => { channel.onmessage = e => resolve(e.data) })
      channel.send('ping')
      return { kind, via, reply: await reply }
    }, to)

    const [A, B, C] = [await open(), await open(), await open()]

    // 1. direct
    const d = await connect(A.page, B.address)
    assert.deepEqual([d.kind, d.reply], ['direct', 'pong:ping'])

    // 2. through a third browser: A and B both know C; their direct path is blocked
    await connect(A.page, C.address); await connect(B.page, C.address)
    await A.page.evaluate(b => window.me.blockDirect.add(b), B.address)
    await B.page.evaluate(a => window.me.blockDirect.add(a), A.address)
    const r = await connect(A.page, B.address)
    assert.deepEqual([r.kind, r.via, r.reply], ['peer', C.address, 'pong:ping'])

    // 3. a Node peer (default WebRTC: werift) connects to a browser
    const N = await Peer.create({ anchors: [a.line()], allowPrivate: true })
    t.after(() => N.close())
    await N.publish()
    const { channel, kind } = await N.connect(C.address)
    const reply = new Promise(resolve => { channel.onmessage = e => resolve(String(e.data)) })
    channel.send('from node')
    assert.equal(kind, 'direct')
    assert.equal(await reply, 'pong:from node')

    // 4. topics: a browser provider is found by a Node peer, and receives its broadcast over the mesh
    await C.page.evaluate(async () => {
      window.heard = []
      const t = await window.me.topic('chess')
      t.subscribe({ message: m => window.heard.push(m) })
      await t.publish()
    })
    const nt = await N.topic('Chess')
    nt.subscribe({})
    await nt.publish()
    const found = await nt.search()
    assert.ok(found.some(f => f.address === C.address && f.presence === 'recent'), 'Node finds the browser provider')
    await until(() => [...N.topics.links.values()].some(l => l.address === C.address), 20000, 200)
    await nt.broadcast({ move: 'e4' })
    const heard = await until(() => C.page.evaluate(() => window.heard.length && window.heard), 10000, 200)
    assert.deepEqual(heard.map(m => [m.from, m.body.move]), [[N.address, 'e4']])

    // 5. neighbours hold extra copies over WebRTC: with every anchor gone, the members still find each other
    assert.ok(await C.page.evaluate(n => window.me.store.find([[...window.me.topics.handles.values()][0].id]).length >= 1, N.address), 'the browser stores the Node peer\'s record')
    await a.close()
    const still = await nt.search()
    assert.ok(still.some(f => f.address === C.address), 'search answered by the neighbour with no anchor up')
  })
}

// Files between two Chromium tabs: a 64 MB file, pulled in blocks and written to the private file system (OPFS)
test('browser (chromium): files of any size, tab to tab, into OPFS', { skip: !playwright && 'playwright not installed' }, async t => {
  const a = await node({ anchor: 'force' })
  const browser = await playwright.chromium.launch()
  t.after(async () => { await browser.close(); await a.close().catch(() => {}) })
  const open = async () => {
    const page = await (await browser.newContext()).newPage()
    page.on('pageerror', e => console.error(e.message))
    await page.goto(`http://127.0.0.1:${a.port}/`)
    const address = await page.evaluate(async () => {
      const { Peer } = await import('/cx/index.js')
      window.me = await Peer.create({ allowPrivate: true })
      await window.me.publish()
      return window.me.address
    })
    return { page, address }
  }
  const [A, B] = [await open(), await open()]
  const MB = 64
  const sum = await A.page.evaluate(async MB => {
    const data = new Uint8Array(MB << 20)
    for (let i = 0; i < data.length; i += 65536) crypto.getRandomValues(data.subarray(i, i + 65536))
    window.shared = window.me.share([new File([data], 'movie.bin', { type: 'video/x-test' })])
    return Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', data))).join()
  }, MB)
  const r = await B.page.evaluate(async from => {
    const { sinks } = await import('/cx/file.js')
    const t = await window.me.files(from)
    const t0 = performance.now()
    const [file] = await t.save(sinks.auto)
    const secs = (performance.now() - t0) / 1000
    const sum = Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', await file.arrayBuffer()))).join()
    const kept = []
    for await (const n of (await (await navigator.storage.getDirectory()).getDirectoryHandle('corvax-files')).keys()) kept.push(n)
    t.close()
    return { name: file.name, type: file.type, size: file.size, sum, secs, kind: t.kind, kept }
  }, A.address)
  console.log(`chromium tab → tab: ${MB} MB in ${r.secs.toFixed(1)} s (${(MB / r.secs).toFixed(0)} MB/s)`)
  assert.equal(r.name, 'movie.bin'); assert.equal(r.type, 'video/x-test'); assert.equal(r.size, MB << 20)
  assert.equal(r.sum, sum)
  assert.equal(r.kept.length, 1, 'written to OPFS (one file, no .have left)')
})

// The homepage app's FILES view as a person uses it: choose files, make a link, open it in another browser, save.
test('browser (chromium): FILES view, link to download', { skip: !playwright && 'playwright not installed' }, async t => {
  const a = await node({ anchor: 'force' })
  const browser = await playwright.chromium.launch()
  t.after(async () => { await browser.close(); await a.close().catch(() => {}) })
  const page = async () => { const p = await (await browser.newContext({ acceptDownloads: true })).newPage(); p.on('pageerror', e => console.error(e.message)); return p }
  const A = await page(), B = await page()
  await A.goto(`http://127.0.0.1:${a.port}/#files`)
  const body = Buffer.alloc(3 * 1048576 + 99, 7)
  await A.locator('input[type=file][multiple]').setInputFiles([{ name: 'one.bin', mimeType: 'application/octet-stream', buffer: body }, { name: 'two.txt', mimeType: 'text/plain', buffer: Buffer.from('two') }])
  await A.getByRole('button', { name: 'Make link' }).click()
  await A.getByRole('button', { name: 'Copy link' }).waitFor({ timeout: 20000 })
  const link = await A.getByRole('textbox', { name: 'Link', exact: true }).inputValue()
  assert.match(link, /#files=[a-z0-9]{52}$/)
  await B.addInitScript(() => { delete window.showSaveFilePicker; delete window.showDirectoryPicker })   // no picker: OPFS, then downloads
  await B.goto(link)
  await B.getByRole('heading', { name: /Receive 2 files/ }).waitFor({ timeout: 20000 }).catch(async e => { console.error('B shows:', await B.locator('main').innerText()); throw e })
  const downloads = []
  B.on('download', d => downloads.push(d))
  await B.getByRole('button', { name: 'Save files' }).click()
  await B.getByText(/your browser is saving the files/).waitFor({ timeout: 30000 })
  await until(() => downloads.length === 2, 5000)
  const got = Object.fromEntries(await Promise.all(downloads.map(async d => [d.suggestedFilename(), await (await import('node:fs/promises')).readFile(await d.path())])))
  assert.ok(got['one.bin'].equals(body)); assert.equal(got['two.txt'].toString(), 'two')
  await A.getByText(/sent/).first().waitFor()
})
