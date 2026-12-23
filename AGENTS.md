# AGENTS.md: rules for agents working on CORVAX

These apply to every automated contributor, the Goober Swarm included. People are welcome to follow them too.

## Before you start
- **[SPEC.md](SPEC.md) comes first.** It defines the protocol. If a change alters what goes over the wire, change the SPEC in the same pull request. If code and SPEC disagree, say so in the pull request; don't pick one silently.
- **`cx/1` only grows.** Released peers must keep working. Add fields that older peers ignore, or announce a new ability and use it only when both sides have it. Never change the meaning of an existing field, limit or signature.
- **[PLAN.md](PLAN.md) lists what is out of scope.** Don't add any of it. If an issue seems to ask for it, stop and say so.
- Do what the issue asks and nothing more. If it is unclear or too large, say so instead of guessing.

## Code
- **The JS core (`src/`) has no runtime dependencies.** It is plain ESM and uses WebCrypto. Only `optionalDependencies` and `devDependencies` exist.
- **`src/` must run in browsers, Node, Bun and Deno.** Host-specific code belongs in `src/host-node.js` or another host (SPEC §11).
- **The `corvax` crate (`rust/corvax`) stays small enough for an ESP32** and must also build without the `webrtc` feature. A transport with large dependencies gets a crate of its own.
- `dist/` is built. Don't commit it.

## Tests
| Command | What |
|---|---|
| `npm ci && npm run build` | once, before the JS tests: some of them load the bundle |
| `npm test` | the JS core; about 6 minutes. Browser tests are skipped unless Playwright is installed |
| `cargo test --manifest-path rust/Cargo.toml` | the Rust crates, against `test/vectors.json` |
| `node scripts/vectors.js` | makes the vectors again, only when the SPEC adds something to them |

- `.goober/verify` lists what must pass before a push. Pull requests run the same tests, plus Chromium, Bun and Deno.
- Use local anchors, as in `test/helpers.js`. Tests must not need the public anchor or the internet; what does is in `test/live/`.
- Add a test for every change in behaviour, also for what must be refused: forged, replayed, too old, too large.
- Never skip, delete or weaken a test to get a green run.

## Never
- Publish or deploy: npm, crates.io, the Worker, the apps or a release. The owner does that.
- Put a key, token or seed in code, tests, issues or messages. Tests make their own keys.
- Push to `main`. Work on a branch and open a pull request.
- If you are a Goober: change `.github/workflows/`. Say what is needed, and a person makes the change.
