#!/usr/bin/env node
// The docs, for the one CORVAX website: every anchor's homepage (DOCS in its menu). Builds
//   src/docs.js   the pages as HTML strings, from site/*.md, SPEC.md and PLAN.md (app.js loads it when DOCS opens;
//                 the JS API page is filled in by app.js from its own API list)
//   docs/         GitHub Pages: only redirects to the website (https://supernihil.party/sites/corvax/)
//   node scripts/site.js          write both
//   node scripts/site.js --check  exit 1 if either is out of date
// No dependencies.
import { readFileSync, writeFileSync, mkdirSync, existsSync, rmSync } from 'node:fs'

const ROOT = new URL('..', import.meta.url).pathname
export const HOME = 'https://supernihil.party/sites/corvax'
const read = p => readFileSync(ROOT + p, 'utf8')
const esc = s => String(s).replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c])
const slug = s => s.toLowerCase().replace(/<[^>]+>/g, '').replace(/[^\w]+/g, '-').replace(/^-|-$/g, '')

export const PAGES = [
  ['overview', 'Overview', 'site/overview.md'],
  ['start', 'Getting started', 'site/start.md'],
  ['api', 'JavaScript API', 'site/api.md'],
  ['rust', 'Rust', 'site/rust.md'],
  ['quic', 'QUIC and rooms (Rust)', 'site/quic.md'],
  ['messaging', 'Topics and post boxes', 'site/messaging.md'],
  ['files', 'Files', 'site/files.md'],
  ['node', 'Run a node', 'site/node.md'],
  ['apps', 'Apps', 'site/apps.md'],
  ['protocol', 'Protocol (SPEC)', 'SPEC.md'],
  ['design', 'Design notes', 'PLAN.md']
]

// Links: other pages (`start.md`, `start.html`, `start.html#x`) and in-page anchors (`#x`) become app routes.
function href (u, page) {
  let m
  if ((m = u.match(/^([\w-]+)\.(?:md|html)(?:#([\w-]+))?$/)) && PAGES.some(p => p[0] === m[1])) return `#docs/${m[1]}${m[2] ? '/' + m[2] : ''}`
  if ((m = u.match(/^#([\w-]+)$/))) return `#docs/${page}/${m[1]}`
  if (/^(SPEC|PLAN)\.md(#.*)?$/.test(u)) return `#docs/${u.startsWith('SPEC') ? 'protocol' : 'design'}`
  if (/^https?:|^mailto:/.test(u)) return u
  return `https://github.com/sloev/CORVAX/blob/main/${u.replace(/^\.?\//, '')}`
}

// ---- Markdown: headings {#id}, paragraphs, lists, tables, fenced code, quotes; inline code, bold, italics, links ----
function inline (s, page) {
  const codes = []
  s = s.replace(/`([^`]+)`/g, (_, c) => `\u0000${codes.push(esc(c)) - 1}\u0000`)
  s = esc(s)
    .replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, (_, t, u) => {
      const to = href(u.replace(/&amp;/g, '&'), page)
      return `<a href="${esc(to)}"${/^https?:/.test(to) ? ' target="_blank" rel="noopener"' : ''}>${t}</a>`
    })
    .replace(/\*\*([^*]+)\*\*/g, '<b>$1</b>').replace(/(^|[\s(])\*([^*\s][^*]*)\*/g, '$1<i>$2</i>')
  return s.replace(/\u0000(\d+)\u0000/g, (_, i) => `<code>${codes[i]}</code>`)
}
export function md (src, page = '') {
  const lines = src.replace(/\r/g, '').split('\n'), out = [], toc = []
  let title = ''
  for (let i = 0; i < lines.length;) {
    const l = lines[i]
    if (/^```/.test(l)) {
      const body = []; i++
      while (i < lines.length && !/^```/.test(lines[i])) body.push(lines[i++])
      i++; out.push(`<pre class="code"><code>${esc(body.join('\n'))}</code></pre>`); continue
    }
    let m
    if ((m = l.match(/^(#{1,4})\s+(.*?)(?:\s+\{#([\w-]+)\})?\s*$/))) {
      const n = m[1].length, id = m[3] || slug(m[2])
      if (n === 1 && !title) { title = m[2]; i++; continue }           // the page title comes from the menu
      if (n === 2) toc.push([id, m[2].replace(/`/g, '')])
      out.push(`<h${n} id="${id}">${inline(m[2], page)}</h${n}>`); i++; continue
    }
    if (/^\|/.test(l)) {
      const rows = []
      while (i < lines.length && /^\|/.test(lines[i])) rows.push(lines[i++])
      const cells = r => r.replace(/^\||\|\s*$/g, '').split(/(?<!\\)\|/).map(c => inline(c.trim().replace(/\\\|/g, '|'), page))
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
      out.push(`<${ordered ? 'ol' : 'ul'}>${items.map(x => `<li>${inline(x, page)}</li>`).join('')}</${ordered ? 'ol' : 'ul'}>`); continue
    }
    if (/^>/.test(l)) {
      const q = []
      while (i < lines.length && /^>/.test(lines[i])) q.push(lines[i++].replace(/^>\s?/, ''))
      out.push(`<blockquote>${inline(q.join(' '), page)}</blockquote>`); continue
    }
    if ((m = l.trim().match(/^\{\{(\w+)\}\}$/))) { out.push(`<div data-slot="${m[1]}"></div>`); i++; continue }
    if (!l.trim()) { i++; continue }
    const p = []
    while (i < lines.length && lines[i].trim() && !/^(```|#{1,4}\s|\||>|\s*([-*]|\d+\.)\s)/.test(lines[i])) p.push(lines[i++])
    out.push(`<p>${inline(p.join(' '), page)}</p>`)
  }
  return { html: out.join('\n'), toc }
}

// ---- outputs ----
function docsModule () {
  const pages = PAGES.map(([id, title, file]) => ({ id, title, ...md(read(file), id) }))
  return `// Generated by scripts/site.js from site/*.md, SPEC.md and PLAN.md: edit those, then run it. The docs in the app (DOCS).
export const PAGES = ${JSON.stringify(pages, null, 1)}
`
}
const redirect = to => `<!doctype html>
<html lang="en"><meta charset="utf-8"><title>CORVAX</title>
<meta http-equiv="refresh" content="0; url=${to}"><link rel="canonical" href="${to}">
<script>location.replace(${JSON.stringify(to)})</script>
<p>CORVAX lives at <a href="${to}">${to}</a>.</p>
`
const files = {
  'src/docs.js': docsModule(),
  'docs/index.html': redirect(HOME + '/'),
  'docs/404.html': redirect(HOME + '/'),
  'docs/.nojekyll': '',
  ...Object.fromEntries(PAGES.map(([id]) => [`docs/docs/${id}.html`, redirect(`${HOME}/#docs/${id}`)]))
}

if (process.argv.includes('--check')) {
  const stale = Object.entries(files).filter(([f, c]) => !existsSync(ROOT + f) || readFileSync(ROOT + f, 'utf8') !== c).map(([f]) => f)
  if (stale.length) { console.error('out of date (node scripts/site.js):', stale.join(', ')); process.exit(1) }
} else {
  for (const f of ['docs/corvax-256.png', 'docs/favicon.ico']) rmSync(ROOT + f, { force: true })
  mkdirSync(ROOT + 'docs/docs', { recursive: true })
  for (const [f, c] of Object.entries(files)) writeFileSync(ROOT + f, c)
  console.log(`wrote src/docs.js (${(files['src/docs.js'].length / 1024).toFixed(0)} KB) and ${Object.keys(files).length - 1} redirect files in docs/`)
}
