// The homepage app as a person uses it: landing page, DOCS/APP/FILES/STATS, identity, peers, messages, topics, updates, persistence.
import test from 'node:test'
import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import { node } from './helpers.js'

let playwright
try { playwright = createRequire(import.meta.url)('playwright') } catch {}
const name = (process.env.BROWSERS || 'chromium').split(',')[0]

test(`homepage app (${name})`, { skip: !playwright && 'playwright not installed' }, async t => {
  const a = await node({ anchor: 'force' })
  const browser = await playwright[name].launch()
  t.after(async () => { await browser.close(); await a.close() })
  const open = async () => {
    const page = await (await browser.newContext()).newPage(), errors = []
    page.on('pageerror', e => errors.push(e.message))
    page.on('dialog', d => d.accept())
    await page.goto(`http://127.0.0.1:${a.port}/`)
    return { page, errors }
  }
  const [A, B] = [await open(), await open()]
  // the page counts its viewers with CORVAX topic presence: a reload is the same visitor, closing leaves at once
  await B.page.getByText('2 people here now').waitFor({ timeout: 20000 })
  const C = await open()
  await A.page.getByText('3 people here now').waitFor({ timeout: 20000 })
  await C.page.reload()
  await C.page.getByText('3 people here now').waitFor({ timeout: 20000 })
  await new Promise(resolve => setTimeout(resolve, 3000))
  assert.ok(await A.page.getByText('3 people here now').isVisible(), 'a reload does not add a visitor')
  await C.page.close({ runBeforeUnload: true })
  await A.page.getByText('2 people here now').waitFor({ timeout: 10000 })
  const tab = (p, label) => p.getByRole('navigation').getByRole('button', { name: label }).click()

  // header: inlined logo; the landing page first, then DOCS (API reference), STATS (known anchors) and back
  assert.match(await A.page.locator('header img').getAttribute('src'), /^data:image\/png;base64,/)
  const view = (p, name) => p.locator('header').getByRole('link', { name, exact: true })
  await A.page.getByRole('link', { name: 'Get started' }).waitFor()
  await view(A.page, 'DOCS').click()
  await A.page.locator('header a[aria-pressed=true]', { hasText: 'DOCS' }).waitFor()
  await A.page.goto(A.page.url().replace(/#.*$/, '') + '#docs/api')
  await A.page.getByText('topic.broadcast(body)').first().waitFor()
  await view(A.page, 'STATS').click()
  await A.page.getByText('Peers listening').waitFor()
  await A.page.getByText('Go online in APP').waitFor()
  assert.ok((await A.page.locator('pre.lines').last().textContent()).includes(a.line()), 'known anchors listed')
  await A.page.reload()
  await A.page.getByText('Peers listening').waitFor()
  for (const p of [A.page, B.page]) await view(p, 'APP').click()

  // identities
  const live = async p => { await p.getByRole('button', { name: 'Create identity' }).click(); await p.getByRole('button', { name: 'Copy address' }).waitFor({ timeout: 15000 }); return p.evaluate(() => window.corvax.address) }
  const addrA = await live(A.page), addrB = await live(B.page)

  // B adds A and sends a message; A sees the conversation
  await tab(B.page, 'Peers')
  await B.page.getByLabel('Peer address').fill(`http://x/#peer=${addrA}`)
  await B.page.getByRole('button', { name: 'Add', exact: true }).click()
  await B.page.getByRole('button', { name: 'Message', exact: true }).click()
  await B.page.getByLabel('Message', { exact: true }).fill('hello A')
  await B.page.getByRole('button', { name: 'Send' }).click()
  await tab(A.page, 'Messages')
  await A.page.getByText('hello A').waitFor({ timeout: 10000 })

  // topics: both join #chess, B finds A there
  for (const p of [A.page, B.page]) {
    await tab(p, 'Discover')
    await p.getByLabel('Topic').fill('Chess')
    await p.getByRole('button', { name: 'Search' }).click()
    await p.getByRole('button', { name: 'Join' }).click()
    await p.getByRole('button', { name: 'Leave' }).waitFor({ timeout: 10000 })
  }
  await B.page.getByRole('button', { name: 'Search' }).click()
  await B.page.getByText(addrA.slice(0, 6)).first().waitFor({ timeout: 10000 })

  // updates: once linked, A shares and B sees it live
  await A.page.waitForFunction(() => window.corvax.topics.links.size > 0, null, { timeout: 20000 })
  await tab(A.page, 'Updates'); await tab(B.page, 'Updates')
  await A.page.getByLabel('Update').fill('e4')
  await A.page.getByRole('button', { name: 'Share' }).click()
  await B.page.getByText('e4', { exact: true }).waitFor({ timeout: 10000 })

  // reload: same identity, back online by itself, topic and peers restored
  await B.page.reload()
  await B.page.getByRole('button', { name: 'Copy address' }).waitFor({ timeout: 15000 })
  assert.equal(await B.page.evaluate(() => window.corvax.address), addrB)
  await tab(B.page, 'Discover'); await B.page.getByText('chess', { exact: true }).waitFor()
  await tab(B.page, 'Peers'); await B.page.getByText(addrA.slice(0, 6)).first().waitFor()

  // Forget (APP → Home, confirmed in our own dialog) clears everything: APP offers a new identity again
  await tab(B.page, 'Home')
  await B.page.getByRole('button', { name: 'Forget my identity' }).click()
  await B.page.getByRole('dialog').getByRole('button', { name: 'Forget' }).click()
  await B.page.waitForLoadState('load')
  await view(B.page, 'APP').click()
  await B.page.getByRole('button', { name: 'Create identity' }).waitFor({ timeout: 10000 })
  assert.deepEqual([...A.errors, ...B.errors], [], 'no page errors')
})
