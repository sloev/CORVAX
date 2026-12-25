# iroh, corrected

`iroh/` is [iroh](https://github.com/n0-computer/iroh) 1.7.0 as published on crates.io (MIT OR Apache-2.0), without its
tests and examples, and with two lines changed in `src/net_report.rs`: `Watchable::new(None)` is
`Watchable::new(Some(report.clone()))`.

**Why:** every 20 to 26 s iroh asks its relay which address it sees us at. The connection for that should stay open, but
iroh forgets the first answer, takes the connection for useless and opens a new one each time. That was most of the
6.7 MB an hour that CORVAX 0.4.3 used on a phone with a connected website.

**Who uses it:** the Android app, through `[patch.crates-io]`. The published crates can't, so they use iroh from
crates.io. A program that uses `corvax-iroh` can add the same patch to its own `Cargo.toml`:

    [patch.crates-io]
    iroh = { git = "https://github.com/sloev/CORVAX", rev = "…" }

**See what differs:** `cargo download iroh==1.7.0`, or the copy in `~/.cargo/registry/src`, then
`diff -r …/iroh-1.7.0/src rust/vendor/iroh/src`.

**A newer iroh:** if `observer` still starts as `None` there, replace this copy and change the two lines again. If iroh
has fixed it, delete this folder and the patch. A patch for another version than the one in `Cargo.lock` does nothing;
cargo only warns that it "was not used in the crate graph".
