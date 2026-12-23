//! The local bridge (SPEC §17): a web page on this device talks to one CORVAX peer that the user allowed.
//! The app around it shows the question and the list, and keeps the secrets.
mod grants;
mod https;
mod page;
mod traffic;

pub use grants::{Question, Who};
pub use https::Https;

use corvax::net::Net;
use corvax::{Identity, Peer};
use corvax_iroh::{Config, Network, Quic};
use grants::Grants;
use traffic::Traffic;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::io::{Error, Result};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::{watch, Notify};

pub const PORT: u16 = 4799;
const LOG: usize = 400;

pub struct Options {
    /// Of the bridge's own CORVAX address: 32 random bytes, kept safe by the app.
    pub seed: [u8; 32],
    /// Of its QUIC endpoint: 32 other random bytes.
    pub endpoint: [u8; 32],
    /// Where grants and the log are kept.
    pub dir: PathBuf,
    /// `PORT`, or 0 for any free one (tests).
    pub port: u16,
    /// Anchor lines, one per line.
    pub anchors: String,
    pub net: Arc<dyn Net>,
    pub network: Network,
}

/// Who has a page open: its grant, when it said hello, how to tell it that another page took over, and a lock for the connection to the peer.
struct Open { grant: String, path: Option<&'static str>, hello: u64, end: Arc<Notify>, busy: Arc<tokio::sync::Mutex<()>> }

/// Clones are the same bridge.
#[derive(Clone)]
pub struct Bridge(Arc<Inner>);
struct Inner {
    peer: Peer,
    quic: Quic,
    port: u16,
    anchors: String,
    joined: AtomicBool,
    grants: Mutex<Grants>,
    /// By peer address and app protocol: one page at a time.
    open: Mutex<HashMap<(String, String), Open>>,
    pages: Mutex<HashMap<String, usize>>,
    /// Counts pages that said hello, to know which one is newer.
    hellos: AtomicU64,
    traffic: Mutex<Traffic>,
    log: Mutex<VecDeque<String>>,
    dir: PathBuf,
    /// Counts what an app would want to show at once: a question, an answer, a page that came or went.
    changed: watch::Sender<u64>,
    /// Counts changes of network.
    network: watch::Sender<u64>,
}

impl Bridge {
    /// Start listening. Works without internet: anchors are asked when a page wants its peer. Fails with
    /// `ErrorKind::AddrInUse` when another program has the port.
    pub async fn start(o: Options) -> Result<Bridge> {
        let listener = TcpListener::bind(("127.0.0.1", o.port)).await?;
        let port = listener.local_addr()?.port();
        std::fs::create_dir_all(&o.dir)?;
        let peer = Peer::new(Identity::new(o.seed), o.net).0;
        let quic = Quic::start(&peer, o.endpoint, Config { network: o.network, idle: None, ..Default::default() }).await?;
        let log = std::fs::read_to_string(o.dir.join("log.txt")).unwrap_or_default().lines().map(String::from).collect();
        let b = Bridge(Arc::new(Inner {
            peer, quic, port, anchors: o.anchors, joined: AtomicBool::new(false), grants: Mutex::new(Grants::open(o.dir.join("grants.json"))),
            open: Mutex::default(), pages: Mutex::default(), hellos: AtomicU64::new(0), traffic: Mutex::default(), log: Mutex::new(log), dir: o.dir, changed: watch::Sender::new(0), network: watch::Sender::new(0),
        }));
        b.note("started");
        let me = b.clone();
        tokio::spawn(async move {
            loop { match listener.accept().await {
                Ok((s, _)) => { tokio::spawn(page::serve(me.clone(), s)); }
                Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
            } }
        });
        Ok(b)
    }
    pub fn port(&self) -> u16 { self.0.port }
    /// The address that peers see.
    pub fn address(&self) -> String { self.0.peer.address() }
    /// Where a peer's endpoint is, when the network can't say (tests).
    pub fn quic(&self) -> &Quic { &self.0.quic }

    /// The question that waits for the user, if any.
    pub fn question(&self) -> Option<Question> { self.0.grants.lock().unwrap().question() }
    pub fn answer(&self, id: &str, allow: bool) -> bool {
        let known = self.0.grants.lock().unwrap().answer(id, allow);
        if known { self.note(if allow { "you allowed a website" } else { "you refused a website" }) }
        self.touch();
        known
    }
    /// Take a permission back. Its page is disconnected.
    pub fn remove(&self, id: &str) -> bool {
        let known = self.0.grants.lock().unwrap().remove(id);
        for o in self.0.open.lock().unwrap().values().filter(|o| o.grant == id) { o.end.notify_one() }
        self.0.traffic.lock().unwrap().forget(id);
        if known { self.note("you removed a website") }
        self.touch();
        known
    }
    /// The device has another network now, or none. `what` is for the log.
    pub async fn network_changed(&self, what: &str) {
        self.note(&format!("network: {what}"));
        self.0.quic.network_changed().await;
        self.0.network.send_modify(|n| *n += 1);
    }
    /// Wait until something changed since `seen` (0 at first). Returns the new count.
    pub async fn changed(&self, seen: u64) -> u64 { self.0.changed.subscribe().wait_for(|n| *n != seen).await.map_or(seen, |n| *n) }
    fn touch(&self) { self.0.changed.send_modify(|n| *n += 1) }

    /// Add a line to the log. It survives a restart. Never put a message or a token in it.
    pub fn note(&self, what: &str) {
        let mut l = self.0.log.lock().unwrap();
        l.push_back(format!("{} {what}", grants::now()));
        while l.len() > LOG { l.pop_front(); }
        let _ = std::fs::write(self.0.dir.join("log.txt"), l.iter().map(|x| format!("{x}\n")).collect::<String>());
    }
    pub fn log(&self) -> Vec<String> { self.0.log.lock().unwrap().iter().rev().cloned().collect() }

    /// Everything an app shows, as JSON.
    pub fn status(&self) -> Value {
        let q = self.question().map(|q| json!({ "id": q.id, "origin": q.who.origin, "address": q.who.address, "ap": q.who.ap }));
        let open = self.0.open.lock().unwrap();
        let grants: Vec<Value> = self.0.grants.lock().unwrap().all().iter().map(|g| {
            let o = open.values().find(|o| o.grant == g.id);
            json!({ "id": g.id, "origin": g.who.origin, "address": g.who.address, "ap": g.who.ap, "page": g.page, "made": g.made, "used": g.used, "open": o.is_some(), "path": o.and_then(|o| o.path) })
        }).collect();
        json!({ "address": self.address(), "question": q, "grants": grants })
    }

    /// How much went each way in the last hour and in the last minute, by grant, as JSON: `{ hour, minute }`, each
    /// `{ seconds, slots, now, grants: { id: [[slot, received, sent], …] } }`. A slot is `seconds` long. One that is missing
    /// is time without a connection, or, in the minute, without traffic.
    pub fn traffic(&self) -> Value { self.0.traffic.lock().unwrap().json() }
    fn count(&self, grant: &str, received: usize, sent: usize) { self.0.traffic.lock().unwrap().add(grant, received, sent) }

    /// Learn the anchors, once.
    async fn join(&self) -> Result<()> {
        use std::sync::atomic::Ordering::Relaxed;
        if self.0.joined.load(Relaxed) { return Ok(()) }
        let (p, a) = (self.0.peer.clone(), self.0.anchors.clone());
        if tokio::task::spawn_blocking(move || p.join(&a)).await.unwrap_or(0) == 0 { return Err(Error::other("no CORVAX anchor answers")) }
        self.0.joined.store(true, Relaxed);
        Ok(())
    }
}
