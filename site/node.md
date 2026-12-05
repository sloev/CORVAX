# Run a node

```sh
npx @sloev/corvax node                     # becomes an anchor when strangers can reach UDP+TCP 4799
npx @sloev/corvax anchor --public-host IP  # the first anchors of a network
npx @sloev/corvax anchors                  # print the anchor book
npx @sloev/corvax send <file|dir>          # offer files (see Files)
npx @sloev/corvax get <address> [dir]      # fetch them
```

- **Apps on the same device** find a node at `http://127.0.0.1:4799` by themselves and use it first (native runtimes
  by default, browsers with `Peer.create({ local: true })`).
- **Browsers** opening a node's `/` get this website: the overview, **DOCS**, **APP** (identity,
  peers, messages, topics) and **STATS**. `curl -s http://node:4799/` gets the plain anchor list.
- **HTTPS pages** need an anchor with an HTTPS origin: `cloudflared tunnel --url http://localhost:4799`, then
  `--web https://…`.
- **A direct connection reveals your IP** to the peer you connect to.

## Cloudflare Worker anchor

```sh
npx wrangler deploy                 # in this repo → https://corvax.<account>.workers.dev
wrangler secret put CORVAX_SEED     # optional: a fixed key (64 hex chars)
node test/worker-check.js https://corvax.<account>.workers.dev
```

HTTPS only: inboxes, **post boxes**, topic storage, Beacons (kept 14 days and mirrored to Mainline via pkarr) and a
rate-limited WebSocket relay as a last resort. No UDP, so no DHT routing or STUN. Post boxes, topic records and
Beacons are stored in the Durable Object's SQLite, so they survive restarts.

## Listing a public anchor

[Add it](https://github.com/sloev/CORVAX/issues/new?template=add-anchor.yml) to `anchors.txt`: the issue checks it
live, and every release ships the listed anchors that answer at release time.
