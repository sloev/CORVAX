// Inboxes: short-lived queues of sealed messages per recipient key, drained by acked long polls.
// Held messages (cx_hold, SPEC §14): a post box for recipients that are offline. A sealed message waits here until its
// `exp` (≤ 7 days) and comes out with the recipient's polls like any other, until acknowledged. Storage that restarts
// (the Worker) passes `persist` to keep them: { add(k, h, seq, exp, msg), drop(k, upTo), expire(now) }.
import { hex } from './bytes.js'
import { sha256 } from './crypto.js'

const INBOX_TTL = 120e3, INBOX_MAX = 64, INBOX_BYTES = 1 << 20, POLL_MAX = 25e3   // per recipient: ≤ 64 messages, ≤ 1 MB
export const HOLD = { max: 7 * 86400e3, msgs: 64, bytes: 1 << 20, total: 20000 }  // per recipient; total across all

export class Inboxes {
  constructor ({ persist } = {}) { this.boxes = new Map(); this.persist = persist; this.heldCount = 0 }
  #box (k) {
    const id = hex(k)
    if (!this.boxes.has(id)) this.boxes.set(id, { seq: 0, msgs: [], held: [], waiter: null })
    const box = this.boxes.get(id), now = Date.now()
    box.msgs = box.msgs.filter(m => now - m.t < INBOX_TTL)
    return box
  }
  #next (box) { return (box.seq = Math.max(box.seq + 1, Date.now())) }   // rises across restarts: a client's `after` stays valid
  async put (to, msg) {
    const box = this.#box(to), h = hex(await sha256(msg))
    if (!box.msgs.some(m => m.h === h)) {                              // retries are idempotent
      box.msgs.push({ seq: this.#next(box), msg, h, t: Date.now() })
      while (box.msgs.length > INBOX_MAX || box.msgs.reduce((n, m) => n + m.msg.length, 0) > INBOX_BYTES) box.msgs.shift()
    }
    box.waiter?.(); box.waiter = null
  }
  // Keep a sealed message for `to` until `exp`. Returns false when it can't be held (full); repeats are no-ops.
  async hold (to, msg, exp) {
    const now = Date.now()
    if (!(exp > now) || exp > now + HOLD.max + 60e3) throw [203, 'exp must be within 7 days']
    const box = this.#box(to), h = hex(await sha256(msg))
    if (box.held.some(m => m.h === h)) return true
    if (box.held.length >= HOLD.msgs || box.held.reduce((n, m) => n + m.msg.length, 0) + msg.length > HOLD.bytes ||
        this.heldCount >= HOLD.total) return false
    const m = { seq: this.#next(box), msg, h, exp }
    box.held.push(m); this.heldCount++
    await this.persist?.add(hex(to), h, m.seq, exp, msg)
    box.waiter?.(); box.waiter = null
    return true
  }
  // Restore held messages after a restart: rows of { k (hex), seq, exp, msg, h }.
  load (rows) {
    for (const r of rows) {
      if (!this.boxes.has(r.k)) this.boxes.set(r.k, { seq: 0, msgs: [], held: [], waiter: null })
      const box = this.boxes.get(r.k)
      box.held.push({ seq: r.seq, msg: r.msg, h: r.h, exp: r.exp }); box.seq = Math.max(box.seq, r.seq); this.heldCount++
    }
  }
  async listen (k, after, signal, wait = POLL_MAX) {
    const box = this.#box(k), now = Date.now()
    box.msgs = box.msgs.filter(m => m.seq > after)                      // acknowledged → deleted
    const before = box.held.length
    box.held = box.held.filter(m => m.seq > after && m.exp > now)
    if (box.held.length !== before) { this.heldCount -= before - box.held.length; await this.persist?.drop(hex(k), after) }
    if (!box.msgs.length && !box.held.length && !signal?.aborted) {
      box.waiter?.()                                                    // a newer poll ends the older one
      await new Promise(resolve => {
        const timer = setTimeout(done, Math.min(Math.max(+wait || POLL_MAX, 1e3), 55e3))
        function done () { clearTimeout(timer); signal?.removeEventListener('abort', done); if (box.waiter === done) box.waiter = null; resolve() }
        box.waiter = done
        signal?.addEventListener('abort', done)
      })
    }
    return [...box.held, ...box.msgs].sort((a, b) => a.seq - b.seq).map(m => ({ seq: m.seq, msg: m.msg }))
  }
  close () { for (const box of this.boxes.values()) box.waiter?.() }
  sweep () {
    const now = Date.now()
    for (const [id, box] of this.boxes) {
      box.msgs = box.msgs.filter(m => now - m.t < INBOX_TTL)
      const n = box.held.length
      box.held = box.held.filter(m => m.exp > now); this.heldCount -= n - box.held.length
      if (!box.msgs.length && !box.held.length && !box.waiter) this.boxes.delete(id)
    }
    this.persist?.expire(now)
  }
}
