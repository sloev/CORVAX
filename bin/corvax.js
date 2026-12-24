#!/usr/bin/env node
// corvax node     [--port 4799] [--anchors <file|url|line>...] [--no-relay] [--no-storage] [--mainline] [--web https://…] [--public-host ip]
// corvax anchor   (same flags; forces anchor mode, for the first anchors of a network)
// corvax anchors  print the anchor book
// corvax id       print this node's address
// corvax resolve <address>
// corvax send <file|folder>...            offer files; prints the address (and a browser link) to fetch them
// corvax get <address|link> [dir]          fetch everything offered into dir (default .); resumes if stopped
import { start } from '../src/node.js'
import { readFile } from 'node:fs/promises'

const [cmd, ...rest] = process.argv.slice(2)
const flags = { anchors: [] }, args = []
for (let i = 0; i < rest.length; i++) {
  const a = rest[i]
  if (!a.startsWith('--')) { args.push(a); continue }
  const k = a.slice(2), v = rest[i + 1] && !rest[i + 1].startsWith('--') ? rest[++i] : true
  if (k === 'anchors') flags.anchors.push(v); else flags[k] = v
}
const anchorText = async s => (s = String(s), /^https?:/.test(s)) ? (await fetch(s)).text() : s.startsWith('corvax-anchor:') ? s : readFile(s, 'utf8').catch(() => s)
const log = (...a) => console.error(...a)

const opts = async extra => ({
  port: +(flags.port || 4799),
  anchors: await Promise.all(flags.anchors.map(anchorText)),
  relayFor: !flags['no-relay'],
  storage: !flags['no-storage'],
  mainline: !!flags.mainline,
  web: typeof flags.web === 'string' ? flags.web : undefined,
  publicHost: typeof flags['public-host'] === 'string' ? flags['public-host'] : undefined,
  lan: !flags['no-lan'],
  log,
  ...extra
})

if (cmd === 'node' || cmd === 'anchor') {
  const node = await start(await opts({ anchor: cmd === 'anchor' ? 'force' : flags['no-anchor'] ? 'off' : 'auto' }))
  console.log(node.line() || `node ${node.key} (not publicly reachable, client only)`)
  const stop = async () => { await node.close(); process.exit(0) }
  process.on('SIGINT', stop); process.on('SIGTERM', stop)
} else if (cmd === 'anchors' || cmd === 'id' || cmd === 'resolve') {
  const node = await start(await opts({ anchor: 'off', lan: cmd === 'anchors', port: 0 }))
  if (cmd === 'id') console.log(node.key)
  if (cmd === 'anchors') console.log(node.book.toText())
  if (cmd === 'resolve') console.log(JSON.stringify(await node.peer.resolve(args[0]), (k, v) => v instanceof Uint8Array ? undefined : v, 2))
  await node.close(); process.exit(0)
} else if (cmd === 'send' || cmd === 'get') {
  await files()
} else {
  console.log('usage: corvax node | anchor | anchors | id | resolve <address> | send <file|folder>... | get <address|link> [dir]   [--port 4799] [--anchors <file|url|line>] [--no-relay] [--no-storage] [--mainline] [--web https://…]')
}

// Files (SPEC §15). Uses node-datachannel when installed (much faster than the default werift).
async function files () {
  const { Peer } = await import('../src/index.js')
  const { fileSources, toDirectory } = await import('../src/file-node.js')
  const ndc = 'node-datachannel/polyfill'
  const RTCPeerConnection = await import(ndc).then(m => m.RTCPeerConnection, () => undefined)
  const me = await Peer.create({ anchors: await Promise.all(flags.anchors.map(anchorText)), RTCPeerConnection })
  const mb = n => `${(n / 1048576).toFixed(1)} MB`
  const quit = async code => { await me.close().catch(() => {}); process.exit(code) }
  process.on('SIGINT', () => quit(130))
  if (cmd === 'send') {
    if (!args.length) { log('corvax send <file|folder>...'); return quit(2) }
    const list = (await Promise.all(args.map(fileSources))).flat()
    await me.publish()
    me.share(list, {
      onconnect: e => log(`${e.from.slice(0, 8)}… connected (${e.kind === 'direct' ? 'direct' : 'relayed'})`),
      onprogress: e => process.stderr.write(`\r${e.from.slice(0, 8)}… ${mb(e.sent)} / ${mb(e.total)}   `),
      onclose: e => log(`\n${e.from.slice(0, 8)}… left after ${mb(e.sent)}`)
    })
    log(`offering ${list.length} file${list.length === 1 ? '' : 's'}, ${mb(list.reduce((n, f) => n + f.size, 0))}. Fetch with:`)
    console.log(`corvax get ${me.address}`)
    log(`or in a browser: ${typeof flags.link === 'string' ? flags.link : 'https://supernihil.party/sites/corvax/#files='}${me.address}\nCtrl-C stops sharing.`)
  } else {
    const address = String(args[0] || '').replace(/^.*[#=]/, '').trim()
    if (!/^[a-z0-9]{52}$/.test(address)) { log('corvax get <address|link> [dir]'); return quit(2) }
    const t0 = Date.now()
    const t = await me.files(address, {
      onstate: e => e.connected ? log(`connected (${e.kind === 'direct' ? 'direct' : 'relayed'})`) : log('connection lost, reconnecting…'),
      onprogress: e => process.stderr.write(`\r${mb(e.got)} / ${mb(e.total)}  ${mb(e.rate)}/s   `)
    })
    log(`${t.files.length} file${t.files.length === 1 ? '' : 's'}: ${t.files.map(f => f.path).slice(0, 5).join(', ')}${t.files.length > 5 ? ', …' : ''}`)
    const out = await t.save(toDirectory(args[1] || '.'))
    log(`\ndone in ${((Date.now() - t0) / 1000).toFixed(1)} s`)
    for (const p of out) console.log(p)
    t.close()
    await quit(0)
  }
}
