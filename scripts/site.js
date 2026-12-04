#!/usr/bin/env node
// The CORVAX website (GitHub Pages, served from docs/): a front page and the docs, from site/*.md, SPEC.md, PLAN.md
// and the JS API reference in src/app.js (the same one anchors show under DOX). No dependencies.
//   node scripts/site.js          write docs/
//   node scripts/site.js --check  exit 1 if docs/ is out of date
import { readFileSync, writeFileSync, mkdirSync, copyFileSync, existsSync } from 'node:fs'

const ROOT = new URL('..', import.meta.url).pathname, OUT = ROOT + 'docs/'
const read = p => readFileSync(ROOT + p, 'utf8')
const esc = s => String(s).replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c])
const slug = s => s.toLowerCase().replace(/<[^>]+>/g, '').replace(/[^\w]+/g, '-').replace(/^-|-$/g, '')

// ---- Markdown: headings {#id}, paragraphs, lists, tables, fenced code, quotes; inline code, bold, italics, links ----
function inline (s) {
  const codes = []
  s = s.replace(/`([^`]+)`/g, (_, c) => `\u0000${codes.push(esc(c)) - 1}\u0000`)
  s = esc(s)
    .replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, (_, t, u) => `<a href="${u.replace(/\.md(#|$)/, '.html$1')}">${t}</a>`)
    .replace(/\*\*([^*]+)\*\*/g, '<b>$1</b>').replace(/(^|[\s(])\*([^*\s][^*]*)\*/g, '$1<i>$2</i>')
  return s.replace(/\u0000(\d+)\u0000/g, (_, i) => `<code>${codes[i]}</code>`)
}
export function md (src) {
  const lines = src.replace(/\r/g, '').split('\n'), out = [], toc = []
  for (let i = 0; i < lines.length;) {
    const l = lines[i]
    if (/^```/.test(l)) {
      const body = []; i++
      while (i < lines.length && !/^```/.test(lines[i])) body.push(lines[i++])
      i++; out.push(`<pre><code>${esc(body.join('\n'))}</code></pre>`); continue
    }
    let m
    if ((m = l.match(/^(#{1,4})\s+(.*?)(?:\s+\{#([\w-]+)\})?\s*$/))) {
      const n = m[1].length, id = m[3] || slug(m[2])
      if (n === 2) toc.push([id, m[2]])
      out.push(`<h${n} id="${id}">${inline(m[2])}</h${n}>`); i++; continue
    }
    if (/^\|/.test(l)) {
      const rows = []
      while (i < lines.length && /^\|/.test(lines[i])) rows.push(lines[i++])
      const cells = r => r.replace(/^\||\|\s*$/g, '').split(/(?<!\\)\|/).map(c => inline(c.trim().replace(/\\\|/g, '|')))
      const [head, , ...body] = rows
      out.push(`<div class="table"><table><thead><tr>${cells(head).map(c => `<th>${c}</th>`).join('')}</tr></thead><tbody>${
        body.map(r => `<tr>${cells(r).map(c => `<td>${c}</td>`).join('')}</tr>`).join('')}</tbody></table></div>`)
      continue
    }
    if (/^\s*([-*]|\d+\.)\s/.test(l)) {
      const ordered = /^\s*\d+\./.test(l), items = []
      while (i < lines.length && (/^\s*([-*]|\d+\.)\s/.test(lines[i]) || (/^\s{2,}\S/.test(lines[i]) && items.length))) {
        if (/^\s*([-*]|\d+\.)\s/.test(lines[i]) && !/^\s{4,}/.test(lines[i])) items.push(lines[i].replace(/^\s*([-*]|\d+\.)\s+/, ''))
        else items[items.length - 1] += ' ' + lines[i].trim()
        i++
      }
      out.push(`<${ordered ? 'ol' : 'ul'}>${items.map(x => `<li>${inline(x)}</li>`).join('')}</${ordered ? 'ol' : 'ul'}>`); continue
    }
    if (/^>/.test(l)) {
      const q = []
      while (i < lines.length && /^>/.test(lines[i])) q.push(lines[i++].replace(/^>\s?/, ''))
      out.push(`<blockquote>${inline(q.join(' '))}</blockquote>`); continue
    }
    if (/^\{\{\w+\}\}$/.test(l.trim())) { out.push(l.trim()); i++; continue }
    if (!l.trim()) { i++; continue }
    const p = []
    while (i < lines.length && lines[i].trim() && !/^(```|#{1,4}\s|\||>|\s*([-*]|\d+\.)\s)/.test(lines[i])) p.push(lines[i++])
    out.push(`<p>${inline(p.join(' '))}</p>`)
  }
  return { html: out.join('\n'), toc }
}

// ---- the JS API reference and the diagram, straight from src/app.js ----
function appConst (name) {
  // the source of `const NAME = <literal>` in src/app.js: an array (brackets matched outside strings) or a template string
  const src = read('src/app.js'), start = src.indexOf(`const ${name} = `)
  if (start < 0) throw new Error(`src/app.js has no ${name}`)
  let i = start + `const ${name} = `.length
  const from = i
  if (src[i] === '`') { i++; while (src[i] !== '`') { if (src[i] === '\\') i++; i++ } return src.slice(from, i + 1) }
  let depth = 0, inStr = null
  for (; i < src.length; i++) {
    const c = src[i]
    if (inStr) { if (c === '\\') i++; else if (c === inStr) inStr = null; continue }
    if (c === "'" || c === '"' || c === '`') inStr = c
    else if (c === '[' || c === '{' || c === '(') depth++
    else if ((c === ']' || c === '}' || c === ')') && --depth === 0) return src.slice(from, i + 1)
  }
  throw new Error(`unterminated ${name}`)
}
function apiHtml () {
  const CDN = 'https://cdn.jsdelivr.net/npm/@sloev/corvax@0.1/dist/corvax.min.js'
  const API = new Function('CDN', `return ${appConst('API')}`)(CDN)
  return API.map(([sig, text, example]) => {
    const [head, ret] = Array.isArray(sig) ? sig : [sig]
    const id = slug(head.split('(')[0])
    return `<section class="api" id="${id}"><h3><code>${esc(head)}</code>${ret ? `<code class="ret">${esc(ret.trim())}</code>` : ''}</h3>
<p>${esc(text)}</p>${example ? `<pre><code>${esc(example)}</code></pre>` : ''}</section>`
  }).join('\n')
}
const diagram = () => `<figure class="diagram">${new Function(`return ${appConst('DIAGRAM')}`)()}</figure>`

// ---- pages ----
const DOCS = [
  ['overview', 'Overview', () => read('site/overview.md')],
  ['start', 'Getting started', () => read('site/start.md')],
  ['api', 'JavaScript API', () => read('site/api.md')],
  ['rust', 'Rust', () => read('site/rust.md')],
  ['messaging', 'Topics and post boxes', () => read('site/messaging.md')],
  ['node', 'Run a node', () => read('site/node.md')],
  ['apps', 'Apps', () => read('site/apps.md')],
  ['protocol', 'Protocol (SPEC)', () => read('SPEC.md')],
  ['design', 'Design notes', () => read('PLAN.md')]
]
const LINKS = [['Docs', 'docs/overview.html'], ['GitHub', 'https://github.com/sloev/CORVAX'], ['npm', 'https://www.npmjs.com/package/@sloev/corvax'], ['crates.io', 'https://crates.io/crates/corvax']]

const CSS = `:root{--bg:#fcfbf8;--fg:#17181c;--mute:#6b6c72;--line:#e4e1da;--card:#f4f2ec;--accent:#c2410c;--code:#f1eee6}
@media (prefers-color-scheme:dark){:root{--bg:#121317;--fg:#ecebe7;--mute:#9a9aa2;--line:#2a2c33;--card:#1a1c22;--accent:#fb923c;--code:#1c1e25}}
*{box-sizing:border-box}html{-webkit-text-size-adjust:100%}body{margin:0;background:var(--bg);color:var(--fg);font:16px/1.6 system-ui,-apple-system,Segoe UI,sans-serif}
a{color:var(--accent);text-decoration:none}a:hover{text-decoration:underline}
header{display:flex;align-items:center;gap:18px;padding:12px 22px;border-bottom:1px solid var(--line);position:sticky;top:0;background:var(--bg);z-index:5}
header .brand{display:flex;align-items:center;gap:10px;font-weight:800;letter-spacing:.12em;color:var(--fg)}header img{width:30px;height:30px}
header nav{margin-left:auto;display:flex;gap:16px;flex-wrap:wrap}header nav a{color:var(--fg);font-weight:600}header nav a.on{color:var(--accent)}
code{font:13.5px/1.5 ui-monospace,SFMono-Regular,Menlo,monospace;background:var(--code);padding:1px 5px;border-radius:5px}
pre{background:var(--code);padding:14px 16px;border-radius:10px;overflow:auto}pre code{background:none;padding:0}
.table{overflow:auto}table{border-collapse:collapse;margin:12px 0;font-size:14.5px}th,td{border:1px solid var(--line);padding:6px 10px;text-align:left;vertical-align:top}th{background:var(--card)}
blockquote{margin:12px 0;padding:8px 14px;border-left:3px solid var(--accent);background:var(--card);border-radius:0 8px 8px 0}
.layout{display:grid;grid-template-columns:230px minmax(0,1fr);gap:36px;max-width:1180px;margin:0 auto;padding:26px 22px 60px}
aside{position:sticky;top:76px;align-self:start;max-height:calc(100vh - 90px);overflow:auto;font-size:14.5px}
aside a{display:block;padding:4px 10px;border-radius:7px;color:var(--fg)}aside a.on{background:var(--card);color:var(--accent);font-weight:700}
aside .sub a{font-size:13px;padding-left:22px;color:var(--mute)}
main.doc h1{margin-top:0;font-size:32px}main.doc h2{margin-top:36px;padding-top:8px;border-top:1px solid var(--line)}
.api{margin:22px 0}.api h3{display:flex;flex-wrap:wrap;gap:8px;align-items:baseline;font-size:16px}.api h3 code{white-space:normal;overflow-wrap:anywhere}main.doc p,main.doc li{overflow-wrap:anywhere}.api .ret{color:var(--mute);background:none}
.diagram{margin:18px 0;max-width:520px;color:var(--fg)}.diagram svg{width:100%;height:auto}
.hero{max-width:980px;margin:0 auto;padding:60px 22px 30px;display:grid;grid-template-columns:1.2fr 1fr;gap:40px;align-items:center}
.hero h1{font-size:46px;line-height:1.1;margin:0 0 14px}.hero p.lead{font-size:19px;color:var(--mute)}
.btn{display:inline-block;padding:9px 16px;border-radius:9px;font-weight:700;border:1px solid var(--line);color:var(--fg);margin:4px 8px 4px 0}.btn.primary{background:var(--accent);border-color:var(--accent);color:#fff}
.cards{max-width:980px;margin:0 auto;padding:10px 22px 30px;display:grid;grid-template-columns:repeat(auto-fit,minmax(220px,1fr));gap:14px}
.card{background:var(--card);border:1px solid var(--line);border-radius:12px;padding:16px 18px}.card h3{margin:0 0 6px;font-size:17px}.card p{margin:0;color:var(--mute);font-size:14.5px}
.wide{max-width:980px;margin:0 auto;padding:0 22px 40px}footer{border-top:1px solid var(--line);padding:20px;text-align:center;color:var(--mute);font-size:13px}
.menu{display:none}
@media (max-width:860px){.layout{grid-template-columns:minmax(0,1fr)}aside{position:static;max-height:none;border:1px solid var(--line);border-radius:10px;padding:6px}.hero{grid-template-columns:1fr;padding-top:34px}.hero h1{font-size:36px}
header nav{display:none}header nav.open{display:flex;position:absolute;top:56px;right:10px;flex-direction:column;background:var(--bg);border:1px solid var(--line);border-radius:10px;padding:10px 16px}.menu{display:block;margin-left:auto;background:none;border:1px solid var(--line);color:var(--fg);border-radius:8px;padding:4px 10px;font-size:18px}}`

function page ({ title, body, base = '', active = '', description = '' }) {
  return `<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>${esc(title)}</title><meta name="description" content="${esc(description || 'CORVAX: find any peer by its key or a topic, from any runtime, and talk directly. No account, no central server required.')}">
<link rel="icon" href="${base}favicon.ico"><meta property="og:image" content="https://sloev.github.io/CORVAX/corvax-256.png">
<style>${CSS}</style></head><body>
<header><a class="brand" href="${base}index.html"><img src="${base}corvax-256.png" alt="">CORVAX</a>
<button class="menu" onclick="document.querySelector('header nav').classList.toggle('open')" aria-label="Menu">☰</button>
<nav>${LINKS.map(([t, u]) => `<a href="${u.startsWith('http') ? u : base + u}"${t === active ? ' class="on"' : ''}>${t}</a>`).join('')}</nav></header>
${body}
<footer>CORVAX · MIT · <a href="https://github.com/sloev/CORVAX">github.com/sloev/CORVAX</a> · <a href="https://buymeacoffee.com/sloev">Buy me a coffee ☕</a></footer>
</body></html>
`
}

function front () {
  const example = `const me = await Peer.create()        // an address, made on this device
await me.publish()                    // now anyone can find you
const { channel } = await me.connect(friend)
channel.send('hello')                 // direct WebRTC`
  const body = `<section class="hero"><div><h1>Find any peer.<br>Talk directly.</h1>
<p class="lead">CORVAX finds people and programs by a key or a topic, from any runtime, and connects them directly.
No account, and no central server required.</p>
<a class="btn primary" href="docs/start.html">Get started</a><a class="btn" href="docs/overview.html">How it works</a><a class="btn" href="https://corvax.sloev.workers.dev">Try it live</a></div>
<div>${diagram()}</div></section>
<section class="cards">
<div class="card"><h3>🔑 Addresses are keys</h3><p>Made on your device. Nothing to register, and they never expire.</p></div>
<div class="card"><h3>🕊 No central server</h3><p>Anchors only introduce peers; anyone can run one, none is trusted. The network heals itself.</p></div>
<div class="card"><h3>🔒 Sealed messages</h3><p>End-to-end encrypted and signed. Post boxes keep them for peers that are offline, up to 7 days.</p></div>
<div class="card"><h3>🧭 Topics</h3><p>Signed presence and short broadcasts: find everyone in a room, a game or an app.</p></div>
</section>
<section class="wide"><h2>Every runtime</h2>
<div class="cards" style="padding:0">
<div class="card"><h3><a href="docs/start.html">JavaScript</a></h3><p>Browsers (no build step), Node ≥ 22, Bun and Deno. Zero runtime dependencies.</p></div>
<div class="card"><h3><a href="docs/rust.html">Rust</a></h3><p>The <code>corvax</code> crate: desktops, servers and the ESP32, checked against the same test vectors.</p></div>
<div class="card"><h3><a href="docs/apps.html">Apps</a></h3><p>A node in the background on Windows, macOS, Linux and Android.</p></div>
<div class="card"><h3><a href="docs/node.html">Anchors</a></h3><p>Run one with <code>npx @sloev/corvax node</code>, or on Cloudflare Workers.</p></div>
</div>
<h2>Four lines</h2><pre><code>${esc(example)}</code></pre>
<p>Used by <a href="https://github.com/goober-swarm/goober-swarm">Goober Swarm</a> to find other swarms and leave them post.</p></section>`
  return page({ title: 'CORVAX: find any peer, talk directly', body })
}

function doc ([id, title, src]) {
  let { html, toc } = md(src())
  html = html.replace('{{api}}', apiHtml()).replace('{{diagram}}', diagram())
  const side = DOCS.map(([d, t]) => `<a href="${d}.html"${d === id ? ' class="on"' : ''}>${esc(t)}</a>` +
    (d === id && toc.length > 1 ? `<div class="sub">${toc.map(([a, t]) => `<a href="#${a}">${inline(t)}</a>`).join('')}</div>` : '')).join('')
  return page({ title: `${title} · CORVAX`, base: '../', active: 'Docs', body: `<div class="layout"><aside>${side}</aside><main class="doc">${html}</main></div>` })
}

const files = { 'index.html': front(), ...Object.fromEntries(DOCS.map(d => [`docs/${d[0]}.html`, doc(d)])), '.nojekyll': '' }
if (process.argv.includes('--check')) {
  const stale = Object.entries(files).filter(([f, c]) => !existsSync(OUT + f) || readFileSync(OUT + f, 'utf8') !== c).map(([f]) => f)
  if (stale.length) { console.error('docs/ is out of date (node scripts/site.js):', stale.join(', ')); process.exit(1) }
} else {
  mkdirSync(OUT + 'docs', { recursive: true })
  for (const [f, c] of Object.entries(files)) writeFileSync(OUT + f, c)
  copyFileSync(ROOT + 'assets/logo/corvax-256.png', OUT + 'corvax-256.png')
  copyFileSync(ROOT + 'assets/logo/favicon.ico', OUT + 'favicon.ico')
  console.log(`wrote ${Object.keys(files).length} files to docs/`)
}
