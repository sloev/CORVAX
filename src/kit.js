// One-call helpers on top of Peer and Topic, for the common cases.
//   presence(onCount, options?) → live count of peers on a topic (default: this page)
//   room(name, onMessage, options?) → everyone on a topic gets everyone's messages
// Options not listed below go to Peer.create (anchors, fallback, allowPrivate, …).
import { Peer } from './peer.js'

const doc = typeof document !== 'undefined' ? document : null
const here = () => typeof location !== 'undefined' ? (location.host + location.pathname).slice(0, 150) : 'default'
// One key per tab (sessionStorage): a reload is the same peer, a new tab another one. Browsers only: Node ≥ 25 has a
// process-wide sessionStorage too, where every call would get the same key (and the peers couldn't see each other).
async function tabPeer (slot, options) {
  const ss = doc ? globalThis.sessionStorage : null
  let seed = null
  try { seed = ss?.getItem(slot) ?? null } catch {}
  const p = await Peer.create({ seed, ...options })
  try { ss?.setItem(slot, p.seed) } catch {}
  return p
}

// Live presence: onCount(n, info) runs whenever the number of peers here changes (you included).
// Hidden or closed tabs leave at once. help (default true): the page also strengthens the network while it is open:
// it keeps a few links to other peers, stores topic records, passes messages on and carries kept ones. That takes
// an inbox and WebRTC links (linked peers see each other's IP). help: false = presence only, no links at all.
export async function presence (onCount = () => {}, { topic = here(), lease = 120e3, help = true, peer, ...options } = {}) {
  const p = peer || await tabPeer('corvax.presence', help ? options : { listen: false, storage: false, relayFor: false, ...options })
  if (!peer && help) p.publish().catch(() => {})                          // reachable, so others can link to it
  const t = await p.topic(topic), others = new Set()
  const info = {
    topic, peer: p,
    get count () { return others.size + 1 },
    get peers () { return [...others] },
    async leave () { off(); doc?.removeEventListener('visibilitychange', visible); await t.close(); if (!peer) await p.close() }
  }
  const off = t.subscribe({ presence: e => {
    e.presence === 'recent' ? others.add(e.address) : others.delete(e.address)
    if (help && e.presence === 'recent') p.meet(e.address)               // other visitors are who we link with
    onCount(info.count, info)
  } })
  const join = () => t.publish({ beacon: false, lease })
  const visible = () => doc.hidden ? t.unpublish() : join().catch(() => {})
  doc?.addEventListener('visibilitychange', visible)
  await join()
  onCount(info.count, info)
  return info
}

// A room: onMessage(body, from) for every message sent by others here. Best effort over the topic mesh
// (≤ 1 KB JSON, ≤ 10 per minute per sender, never stored). Members connect over WebRTC, so they see each other's IP.
export async function room (name, onMessage = () => {}, { peer, ...options } = {}) {
  const p = peer || await tabPeer('corvax.room', options)
  const t = await p.topic(name)
  const off = t.subscribe({ message: m => onMessage(m.body, m.from) })
  await t.publish()
  return {
    topic: name, peer: p,
    send: body => t.broadcast(body),
    async leave () { off(); await t.close(); if (!peer) await p.close() }
  }
}
