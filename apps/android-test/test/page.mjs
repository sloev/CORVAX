// Stands in for the test page:  node page.mjs refuse | reach <address>     (Node 22 or later)
import { request } from 'node:http'

const [mode, to] = process.argv.slice(2), PAGE = 'https://goober-swarm.github.io'
const open = (headers) => new Promise(resolve => {
  const w = new WebSocket('ws://127.0.0.1:4797/', { headers })
  w.onopen = () => resolve(w); w.onerror = () => resolve(null)
})
const ask = (w, q) => new Promise((resolve, reject) => { w.onclose = () => reject(new Error('closed')); w.onmessage = e => resolve(JSON.parse(e.data)); w.send(JSON.stringify(q)) })
const fail = s => { console.error(s); process.exit(1) }

if (mode === 'refuse') {
  for (const headers of [{ origin: 'https://evil.example' }, { origin: PAGE + '.evil.example' }, {}]) if (await open(headers)) fail(`let in: ${JSON.stringify(headers)}`)
  // our page's name on another host, as in DNS rebinding: a plain request, since WebSocket sets the host itself
  const status = await new Promise((resolve, reject) => {
    const r = request({ host: '127.0.0.1', port: 4797, headers: { host: 'evil.example:4797', origin: PAGE, connection: 'Upgrade', upgrade: 'websocket', 'sec-websocket-version': 13, 'sec-websocket-key': 'dGhlIHNhbXBsZSBub25jZQ==' } })
    r.on('response', a => resolve(a.statusCode)); r.on('upgrade', a => resolve(a.statusCode)); r.on('error', reject); r.end()
  })
  if (status !== 403) fail(`another host name: ${status}`)
  const w = await open({ origin: PAGE })
  if (!w || (await ask(w, { t: 'echo', n: 7 })).n !== 7) fail('our page got no answer')
} else {
  const began = Date.now()
  let good = 0
  while (good < 3) {
    if (Date.now() - began > 90e3) fail('no replies for 90 s')
    const w = await open({ origin: PAGE })
    if (w) try { for (; good < 3;) { const a = await ask(w, { t: 'ping', to, n: Date.now() }); console.log(JSON.stringify(a)); good = a.ok ? good + 1 : 0; if (!a.ok) break } } catch (e) { console.log(e.message) }
    w?.close()
    if (good < 3) await new Promise(r => setTimeout(r, 1000))
  }
  console.log(`3 replies after ${((Date.now() - began) / 1000).toFixed(1)} s`)
}
process.exit(0)
