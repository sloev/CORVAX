// Files on disk for Node, Bun and Deno (SPEC §15): sources that read a path block by block, and a sink that writes
// blocks in place into "<name>.part" (with "<name>.part.have", the finished blocks, so a restarted download resumes),
// renamed to <name> when complete. Not part of the browser bundle.
import { open, stat, readdir, rename, rm, mkdir, readFile, writeFile } from 'node:fs/promises'
import { join, basename, relative, dirname, sep } from 'node:path'
import { BLOCK, safePath } from './file.js'

const TYPES = { txt: 'text/plain', html: 'text/html', json: 'application/json', png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', gif: 'image/gif', webp: 'image/webp', mp4: 'video/mp4', mp3: 'audio/mpeg', pdf: 'application/pdf', zip: 'application/zip' }

// One path → sources: a file, or every file under a directory (with paths relative to its parent).
export async function fileSources (path) {
  const s = await stat(path)
  if (!s.isDirectory()) return [await fileSource(path)]
  const out = [], base = dirname(path)
  const walk = async d => {
    for (const e of await readdir(d, { withFileTypes: true })) {
      const p = join(d, e.name)
      if (e.isDirectory()) await walk(p); else if (e.isFile()) out.push(await fileSource(p, relative(base, p).split(sep).join('/')))
    }
  }
  await walk(path)
  return out
}

export async function fileSource (path, rel = basename(path)) {
  const s = await stat(path), name = basename(path)
  let fh = null
  return {
    name, path: rel, size: s.size, mtime: Math.floor(s.mtimeMs), type: TYPES[name.split('.').pop().toLowerCase()] || '',
    async read (pos, len) {
      fh ||= await open(path, 'r')
      const now = await fh.stat()
      if (now.size !== s.size || Math.floor(now.mtimeMs) !== Math.floor(s.mtimeMs)) throw new Error(`${name} changed on disk`)
      const buf = new Uint8Array(len)
      let n = 0
      while (n < len) { const r = await fh.read(buf, n, len - n, pos + n); if (!r.bytesRead) break; n += r.bytesRead }
      return n === len ? buf : buf.subarray(0, n)
    },
    close: () => fh?.close()
  }
}

// sinkFor that saves into a directory, keeping relative paths. close() → the final path.
export function toDirectory (dir) {
  return async f => {
    const target = join(dir, ...safePath(f.path).split('/')), part = target + '.part', side = part + '.have'
    await mkdir(dirname(target), { recursive: true })
    const n = Math.ceil(f.size / BLOCK) || 1
    let have = new Uint8Array(Math.ceil(n / 8)), fresh = true
    try {
      const old = await readFile(side), meta = JSON.parse(await readFile(side + '.json', 'utf8'))
      if (meta.size === f.size && meta.mtime === f.mtime && old.length === have.length) { have = new Uint8Array(old); fresh = false }
    } catch {}
    if (fresh) await writeFile(side + '.json', JSON.stringify({ size: f.size, mtime: f.mtime }))
    const fh = await open(part, fresh ? 'w' : 'r+')
    let count = 0
    const flush = async () => { await fh.datasync?.(); await writeFile(side, have) }
    return {
      have: () => { const r = []; for (let b = 0; b < n; b++) if (have[b >> 3] & (1 << (b & 7))) r.push(b); return r },
      async write (pos, bytes) { let w = 0; while (w < bytes.length) w += (await fh.write(bytes, w, bytes.length - w, pos + w)).bytesWritten },
      async done (b) { have[b >> 3] |= 1 << (b & 7); if (++count % 16 === 0) await flush() },
      async close () {
        await fh.truncate(f.size); await fh.close()
        await rename(part, target)
        await rm(side, { force: true }); await rm(side + '.json', { force: true })
        return target
      },
      abort: () => flush().then(() => fh.close()).catch(() => {})
    }
  }
}
