// Stands in for a web page:  node page.mjs refuse | ask <address> <file> | reach <address> <file> | stay <address> <file>
// `ask` waits for the user's answer and keeps the token in <file>; `reach` uses it, and wants three replies.
// `stay` talks for 80 seconds, with messages of different sizes. Node 22 or later.
import { request } from 'node:http'
import { readFileSync, writeFileSync } from 'node:fs'

const [mode, to, file] = process.argv.slice(2), PAGE = 'https://page.example'
const fail = s => { console.error(s); process.exit(1) }
const sleep = ms => new Promise(r => setTimeout(r, ms))
/** The HTTP status of a handshake. */
const status = headers => new Promise((resolve, reject) => {
  const r = request({ host: '127.0.0.1', port: 4799, path: '/bridge', headers: { host: '127.0.0.1:4799', connection: 'Upgrade', upgrade: 'websocket', 'sec-websocket-version': 13, 'sec-websocket-key': 'dGhlIHNhbXBsZSBub25jZQ==', ...headers } })
  r.on('response', a => resolve(a.statusCode)); r.on('upgrade', (a, s) => { s.destroy(); resolve(a.statusCode) }); r.on('error', reject); r.end()
})
const open = () => new Promise(resolve => {
  const w = new WebSocket('ws://127.0.0.1:4799/bridge', { headers: { origin: PAGE } })
  w.onopen = () => resolve(w); w.onerror = () => resolve(null)
})

if (mode === 'refuse') {
  for (const [headers, want] of [[{ origin: PAGE }, 101], [{ origin: 'http://page.example' }, 403], [{}, 403], [{ origin: PAGE, host: 'evil.example:4799' }, 403]]) {
    const got = await status(headers)
    if (got !== want) fail(`${JSON.stringify(headers)}: ${got}, not ${want}`)
  }
  process.exit(0)
}
const token = mode !== 'ask' ? readFileSync(file, 'utf8') : undefined, began = Date.now()
let good = 0
const enough = mode === 'stay' ? 80 : 3
while (good < enough) {
  if (Date.now() - began > 120e3) fail('no replies for 120 s')
  const w = await open()
  if (w) await new Promise(done => {
    let sent = 0
    const next = () => { sent = Date.now(); w.send(JSON.stringify({ t: 'send', id: 1, d: sent + (mode === 'stay' ? ' '.repeat(Math.random() * 5000) : '') })) }
    const late = setInterval(() => { if (sent && Date.now() - sent > 8000) { console.log('no reply for 8 s'); w.close() } if (Date.now() - began > 120e3) w.close() }, 500)
    w.onclose = () => { clearInterval(late); done() }
    w.onmessage = e => {
      const m = JSON.parse(e.data)
      if (m.t !== 'data') console.log(((Date.now() - began) / 1000).toFixed(1), e.data.replace(/"token":"[^"]*"/, '"token":"…"'))
      if (m.t === 'grant') writeFileSync(file, m.token)
      if (mode !== 'ask' && ['ask', 'removed', 'refused', 'bad', 'busy'].includes(m.t)) fail(m.t)
      if (mode === 'ask' && ['removed', 'refused', 'bad', 'busy'].includes(m.t)) fail(m.t)
      if (m.t === 'state' && m.state === 'connected' && !sent) next()
      if (m.t === 'state' && m.state === 'connecting') { sent = 0; good = 0 }
      if (m.t === 'data' && m.d.trim() === String(sent)) { console.log(`reply in ${Date.now() - sent} ms`); if (++good === enough) w.close(); else if (mode === 'stay') setTimeout(next, 1000); else next() }
    }
    w.send(JSON.stringify({ t: 'hello', v: 1, to, ap: 'echo/1', ask: 'emulator-test-0001', token, page: PAGE + '/app/#home' }))
  })
  if (good < enough) await sleep(1000)
}
console.log(`${enough} replies after ${((Date.now() - began) / 1000).toFixed(1)} s`)
process.exit(0)
