//! Opening connections: by CORVAX address, one per peer and app protocol, each with the signed hello of SPEC §16.
use crate::hello::{advertise, endpoint_of, read_frame, write_frame, Dialer, Endpoints, First, APP, BINARY, CX, MAX_HELLO};
use crate::link::{close, why, Limits, Link, Own, Streams};
use crate::relays::Relays;
use crate::room::{Room, MAX_WIRE};
use corvax::conn::{code, Closed, Connection, Transport};
use corvax::text::{key32, z32};
use corvax::Peer;
use iroh::address_lookup::memory::MemoryLookup;
use iroh::endpoint::{presets, ConnectionError, RecvStream, SendStream, VarInt};
use iroh_gossip::Gossip;
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayMode, SecretKey};
use std::collections::HashMap;
use std::io::{Error, ErrorKind, Result};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, Mutex as AsyncMutex, Notify, Semaphore};
use tokio::time::timeout;

const ALPN: &[u8] = b"cx/1";
/// iroh-gossip's protocol, for the rooms of CORVAX peers only (SPEC §16).
const ROOMS: &[u8] = b"cx-gossip/1";
const HELLO: Duration = Duration::from_secs(10);
/// Two connections this close together may come from both sides dialling at once.
const AT_ONCE: Duration = Duration::from_secs(10);
/// Strangers may have this many hellos going at the same time.
const MAX_HELLOS: usize = 32;

/// How peers find and reach each other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Network {
    /// iroh's public relays and address lookup: works behind most NATs, and through a relay when nothing else does.
    #[default]
    Internet,
    /// This machine only: no relay and no lookup. Peers reach what `Quic::add_route` names. For tests.
    Loopback,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub network: Network,
    /// Take incoming connections: plain ones, and those for these app protocols. None: only dial.
    pub listen: Option<Vec<String>>,
    /// Open connections at most, dialled and accepted together. More are refused with `code::BUSY`.
    pub max_connections: usize,
    /// Bytes that may wait on one connection in each direction (at least one message, 1 MiB). Then the sender waits.
    pub max_waiting: usize,
    /// Close a connection that carried no message for this long. None: never.
    pub idle: Option<Duration>,
}
impl Default for Config {
    fn default() -> Self { Config { network: Network::default(), listen: None, max_connections: 64, max_waiting: 4 << 20, idle: Some(Duration::from_secs(600)) } }
}

type Key = (String, Option<String>);         // address, app protocol
#[derive(Default)]
struct Slot { dialling: usize, link: Weak<Link>, held: Option<Arc<Link>>, taken: bool }     // held: for the dials that wait for it; taken: one got it
/// One `connect` under way. When the last one ends, whatever way, nothing is held for it any longer.
struct Dialling<'a> { quic: &'a Quic, key: &'a Key }
impl Drop for Dialling<'_> {
    fn drop(&mut self) {
        let held = {
            let mut slots = self.quic.0.slots.lock().unwrap();
            let Some(s) = slots.get_mut(self.key) else { return };
            s.dialling -= 1;
            if s.dialling > 0 { return }
            let (held, taken) = (s.held.take(), std::mem::take(&mut s.taken));
            held.filter(|l| !taken && !l.ours)
        };
        // it came in too late for the `connect` that waited: then it is an incoming connection like any other
        if let Some(l) = held { self.quic.deliver(l) }
    }
}

/// QUIC between CORVAX peers, through iroh. Clones share one endpoint.
#[derive(Clone)]
pub struct Quic(pub(crate) Arc<Inner>);
pub(crate) struct Inner {
    pub peer: Peer,
    pub ep: Endpoint,
    routes: MemoryLookup,
    config: Config,
    slots: Mutex<HashMap<Key, Slot>>,
    change: Notify,
    incoming: (mpsc::Sender<Arc<Link>>, AsyncMutex<mpsc::Receiver<Arc<Link>>>),
    hellos: Semaphore,
    pub rt: Handle,
    own: OnceLock<Arc<Own>>,
    pub gossip: Gossip,
    relays: Option<Relays>,
    ours: bool,             // we made the endpoint, so we close it
}

/// What became of a dial.
enum Failed { Refused(Closed), Duplicate, Other(Error) }
impl From<Error> for Failed { fn from(e: Error) -> Self { Failed::Other(e) } }
fn failed(e: ConnectionError) -> Failed {
    let c = why(&e);
    match (&e, c.code) {
        (ConnectionError::ApplicationClosed(_), code::DUPLICATE) => Failed::Duplicate,
        (ConnectionError::ApplicationClosed(_), code::REFUSED) => Failed::Refused(c),
        (ConnectionError::ApplicationClosed(_), code::BUSY) => Failed::Other(Error::new(ErrorKind::ResourceBusy, c)),
        _ => Failed::Other(Error::new(ErrorKind::ConnectionAborted, c)),
    }
}

impl Quic {
    /// Start, with a small async runtime of its own. `key` is the endpoint's secret key: 32 random bytes, kept across
    /// restarts and not the CORVAX seed. When this listens, it adds the field `q` to the peer's Beacon: call
    /// `peer.publish` after it. Not for use inside an async runtime (see `start`).
    pub fn bind(peer: &Peer, key: [u8; 32], config: Config) -> Result<Quic> {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("corvax-quic").enable_all().build()?;
        let q = rt.block_on(Self::start(peer, key, config))?;
        let _ = q.0.own.set(Arc::new(Own(Some(rt))));
        Ok(q)
    }
    /// The same on the async runtime this is called from. Use the `…_async` calls then.
    pub async fn start(peer: &Peer, key: [u8; 32], config: Config) -> Result<Quic> {
        let relays = (config.network == Network::Internet).then(Relays::default);
        let b = match &relays {
            Some(r) => Endpoint::builder(presets::N0).relay_mode(r.mode()),
            None => Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled).clear_ip_transports().bind_addr("127.0.0.1:0").map_err(Error::other)?,
        };
        let ep = b.secret_key(SecretKey::from_bytes(&key)).alpns(Self::alpns().map(<[u8]>::to_vec).to_vec()).bind().await.map_err(Error::other)?;
        if let Some(r) = &relays { r.follow(&ep) }
        let q = Self::with(peer, ep, config, relays, true);
        let me = Arc::downgrade(&q.0);
        let ep = q.0.ep.clone();
        let handshakes = Arc::new(Semaphore::new(MAX_HELLOS));
        q.0.rt.spawn(async move {
            while let Some(i) = ep.accept().await {
                let Some(inner) = me.upgrade() else { break };
                let Ok(going) = handshakes.clone().try_acquire_owned() else { i.refuse(); continue };
                inner.rt.clone().spawn(async move {
                    let conn = timeout(HELLO, async { i.await }).await;
                    drop(going);
                    if let Ok(Ok(conn)) = conn { Quic(inner).handle(conn).await }
                });
            }
        });
        Ok(q)
    }
    /// On an iroh endpoint that the app runs itself, for example because it speaks other protocols too. The app adds
    /// `Quic::alpns` to the endpoint and hands connections with one of those to `handle`. Call it on an async runtime.
    pub fn on(peer: &Peer, ep: Endpoint, config: Config) -> Quic { Self::with(peer, ep, config, None, false) }
    fn with(peer: &Peer, ep: Endpoint, config: Config, relays: Option<Relays>, ours: bool) -> Quic {
        let routes = MemoryLookup::new();
        if let Ok(l) = ep.address_lookup() { l.add(routes.clone()) }
        if config.listen.is_some() { peer.set_transport_field("q", Some(advertise(ep.secret_key(), &peer.0.id.ed_pub))) }
        let gossip = Gossip::builder().alpn(ROOMS).max_message_size(MAX_WIRE).spawn(ep.clone());
        let (tx, rx) = mpsc::channel(config.max_connections.max(1));
        Quic(Arc::new(Inner { peer: peer.clone(), ep, routes, config, slots: Mutex::default(), change: Notify::new(), incoming: (tx, AsyncMutex::new(rx)),
            hellos: Semaphore::new(MAX_HELLOS), rt: Handle::current(), own: OnceLock::new(), gossip, relays, ours }))
    }
    pub fn alpns() -> [&'static [u8]; 2] { [ALPN, ROOMS] }

    /// Where this endpoint listens on this machine.
    pub fn local_addresses(&self) -> Vec<SocketAddr> { self.0.ep.bound_sockets() }
    /// The endpoint's public ID. For display and `add_route` only: peers are known by their CORVAX address.
    pub fn endpoint_id(&self) -> [u8; 32] { *self.0.ep.id().as_bytes() }
    /// Tell where an endpoint can be reached, when the app knows it and the network can't say.
    pub fn add_route(&self, endpoint_id: [u8; 32], at: &[SocketAddr]) {
        if let Ok(id) = EndpointId::from_bytes(&endpoint_id) { self.0.routes.add_endpoint_info(at.iter().fold(EndpointAddr::new(id), |a, s| a.with_ip_addr(*s))) }
    }
    /// The device moved to another network. Only needed on Android, where the system tells the app and nobody else.
    pub async fn network_changed(&self) {
        if let Some(r) = &self.0.relays { r.look_again() }
        self.0.ep.network_change().await
    }
    /// Close every connection and the endpoint. It takes up to 3 s, to deliver what was sent.
    pub async fn shutdown(&self) {
        self.0.peer.set_transport_field("q", None);
        let open: Vec<_> = self.0.slots.lock().unwrap().values().filter_map(|s| s.link.upgrade()).collect();
        for l in &open { l.close(code::DONE, "") }
        let _ = timeout(Duration::from_secs(3), async { for l in &open { l.closed_async().await; } }).await;
        let _ = self.0.gossip.shutdown().await;
        if self.0.ours { self.0.ep.close().await }
    }

    /// Join a room: every peer that joined the topic `name` gets what any of them sends. See `Room`.
    pub async fn join_async(&self, name: &str) -> Result<Room> { Room::join(self.clone(), name).await }
    /// The same, blocking.
    pub fn join(&self, name: &str) -> Result<Room> { self.0.rt.block_on(self.join_async(name)) }

    /// Connect to a peer by its CORVAX address. An open connection to it, for the same app protocol, is used again.
    pub async fn connect_async(&self, address: &str, ap: Option<&str>, within: Duration) -> Result<Arc<Link>> {
        let until = tokio::time::Instant::now() + within;
        let key: Key = (address.into(), ap.map(String::from));
        if let Some(l) = self.dial_begins(&key) { return Ok(l) }
        let _dialling = Dialling { quic: self, key: &key };
        let r = tokio::select! {
            r = tokio::time::timeout_at(until, self.dial(&key)) => r.unwrap_or_else(|_| Err(Error::new(ErrorKind::TimedOut, "no answer").into())),
            l = self.arrives(&key) => Ok(l),                                   // they dialled us meanwhile
        };
        let r = match r {
            Err(Failed::Duplicate) => tokio::time::timeout_at(until, self.arrives(&key)).await.map_err(|_| Error::new(ErrorKind::TimedOut, "no answer")),
            Ok(l) => Ok(l),
            Err(Failed::Refused(c)) => Err(Error::new(ErrorKind::ConnectionRefused, c)),
            Err(Failed::Other(e)) => Err(e),
        };
        if r.is_ok() { if let Some(s) = self.0.slots.lock().unwrap().get_mut(&key) { s.taken = true } }
        r
    }
    /// The next connection a peer opened to us.
    pub async fn accept_async(&self) -> Result<Arc<Link>> {
        if self.0.config.listen.is_none() { return Err(Error::new(ErrorKind::Unsupported, "not listening")) }
        self.0.incoming.1.lock().await.recv().await.ok_or_else(|| Error::other("closed"))
    }

    /// To `accept`. When the app doesn't take them, they don't pile up.
    fn deliver(&self, l: Arc<Link>) { if let Err(mpsc::error::TrySendError::Full(l)) = self.0.incoming.0.try_send(l) { l.close(code::BUSY, "busy") } }
    fn dial_begins(&self, key: &Key) -> Option<Arc<Link>> {
        let mut slots = self.0.slots.lock().unwrap();
        let s = slots.entry(key.clone()).or_default();
        if let Some(l) = s.link.upgrade().filter(|l| l.is_open()) { return Some(l) }
        s.dialling += 1;
        None
    }
    async fn arrives(&self, key: &Key) -> Arc<Link> {
        loop {
            let changed = self.0.change.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            if let Some(l) = self.0.slots.lock().unwrap().get(key).and_then(|s| s.link.upgrade()).filter(|l| l.is_open()) { return l }
            changed.await;
        }
    }
    pub(crate) fn listens(&self) -> bool { self.0.config.listen.is_some() }
    fn open(&self) -> usize {
        let mut slots = self.0.slots.lock().unwrap();
        slots.retain(|_, s| s.dialling > 0 || s.link.strong_count() > 0);
        slots.values().filter(|s| s.link.upgrade().is_some_and(|l| l.is_open())).count()
    }
    /// No room for one more, unless it replaces one.
    fn full(&self, key: &Key) -> bool { self.open() >= self.0.config.max_connections && !self.0.slots.lock().unwrap().get(key).and_then(|s| s.link.upgrade()).is_some_and(|l| l.is_open()) }
    fn lower(&self, address: &str) -> bool { key32(address).is_some_and(|k| self.0.peer.0.id.ed_pub < k) }

    /// A connection whose hello is complete takes its place. When another one is open, one of the two stays: both
    /// sides must choose the same one. Returns the one that stays, and whether an app is waiting for it already.
    fn settle(&self, key: &Key, new: Arc<Link>) -> (Arc<Link>, bool) {
        let (stays, goes, waiting) = {
            let mut slots = self.0.slots.lock().unwrap();
            let s = slots.entry(key.clone()).or_default();
            let old = s.link.upgrade().filter(|l| l.is_open());
            let keep_old = old.as_ref().is_some_and(|o| o.ours != new.ours && o.since.elapsed() < AT_ONCE && o.ours == self.lower(&key.0));
            let (stays, goes) = if keep_old { (old.unwrap(), Some(new)) } else { (new, old) };
            s.link = Arc::downgrade(&stays);
            if s.dialling > 0 { s.held = Some(stays.clone()) }
            (stays, goes, s.dialling > 0)
        };
        if let Some(l) = goes { l.close(code::DUPLICATE, "duplicate") }
        self.0.change.notify_waiters();
        (stays, waiting)
    }
    fn link(&self, key: &Key, ours: bool, conn: iroh::endpoint::Connection, s: Streams) -> Arc<Link> {
        let limits = Limits { waiting: self.0.config.max_waiting.max(corvax::conn::MAX_MESSAGE), idle: self.0.config.idle };
        Link::start(self.0.peer.clone(), key.0.clone(), key.1.clone(), ours, conn, s, limits, self.0.rt.clone(), self.0.own.get().cloned())
    }

    async fn dial(&self, key: &Key) -> std::result::Result<Arc<Link>, Failed> {
        let to = key32(&key.0).ok_or_else(|| Error::new(ErrorKind::InvalidInput, "not a CORVAX address"))?;
        if to == self.0.peer.0.id.ed_pub { return Err(Error::new(ErrorKind::InvalidInput, "that is our own address").into()) }
        if self.open() >= self.0.config.max_connections { return Err(Error::new(ErrorKind::ResourceBusy, busy()).into()) }
        let started = Instant::now();
        let first = self.endpoint(&key.0, false).await?;
        match self.dial_at(key, to, first).await {
            Err(Failed::Other(e)) => {
                // the Beacon may be older than its owner's endpoint key: read it again, once
                match self.endpoint(&key.0, true).await { Ok(now) if now != first => self.dial_at(key, to, now).await, _ => { log::debug!("{}: {e} after {:?}", key.0, started.elapsed()); Err(Failed::Other(e)) } }
            }
            r => r,
        }
    }
    pub(crate) async fn endpoint(&self, address: &str, again: bool) -> Result<EndpointId> {
        let (p, a) = (self.0.peer.clone(), address.to_string());
        let b = tokio::task::spawn_blocking(move || if again { p.resolve_again(&a) } else { p.resolve(&a) }).await.map_err(Error::other)?;
        let b = b.ok_or_else(|| Error::new(ErrorKind::NotFound, format!("no record for {address}")))?;
        endpoint_of(&b).ok_or_else(|| Error::new(ErrorKind::Unsupported, "this peer doesn't take QUIC connections"))
    }
    async fn dial_at(&self, key: &Key, to: [u8; 32], endpoint: EndpointId) -> std::result::Result<Arc<Link>, Failed> {
        let conn = timeout(HELLO, self.0.ep.connect(endpoint, ALPN)).await.map_err(|_| Error::new(ErrorKind::TimedOut, "unreachable"))?.map_err(|e| Error::new(ErrorKind::NotConnected, e))?;
        conn.set_max_concurrent_bi_streams(VarInt::from_u32(0));
        conn.set_max_concurrent_uni_streams(VarInt::from_u32(0));
        let ends = Endpoints { dialer: self.0.ep.id(), acceptor: endpoint };
        let me = &self.0.peer.0.id;
        let hello = async {
            let (mut tx, mut rx) = conn.open_bi().await.ok()?;
            let d = Dialer::new(me, to, key.1.as_deref(), ends);
            tx.write_all(&[CX]).await.ok()?;
            write_frame(&mut tx, BINARY, &d.m1).await.ok()?;
            let (BINARY, m2) = read_frame(&mut rx, MAX_HELLO).await.ok()? else { return Some(None) };
            let Some(m3) = d.finish(me, &m2) else { return Some(None) };
            write_frame(&mut tx, BINARY, &m3).await.ok()?;
            let mut app = conn.open_bi().await.ok()?;
            app.0.write_all(&[APP]).await.ok()?;
            Some(Some(Streams { cx: (tx, rx), app }))
        };
        match timeout(HELLO, hello).await {
            Ok(Some(Some(s))) => Ok(self.settle(key, self.link(key, true, conn, s)).0),
            Ok(Some(None)) => { close(&conn, &Closed::new(code::PROTOCOL, "bad hello")); Err(Error::new(ErrorKind::InvalidData, "the other side didn't prove its address").into()) }
            Ok(None) => Err(match timeout(Duration::from_secs(1), conn.closed()).await { Ok(e) => failed(e), Err(_) => Error::new(ErrorKind::ConnectionAborted, "lost").into() }),
            Err(_) => { close(&conn, &Closed::new(code::PROTOCOL, "no hello")); Err(Error::new(ErrorKind::TimedOut, "no hello").into()) }
        }
    }

    /// An incoming connection with one of our ALPNs. Only needed with `Quic::on`.
    pub async fn handle(&self, conn: iroh::endpoint::Connection) {
        if conn.alpn() == ROOMS { let _ = self.0.gossip.handle_connection(conn).await; return }
        conn.set_max_concurrent_uni_streams(VarInt::from_u32(0));
        conn.set_max_concurrent_bi_streams(VarInt::from_u32(2));
        let r = match self.0.hellos.try_acquire() {
            Ok(_going) => match timeout(HELLO, self.greet(&conn)).await { Ok(r) => r, Err(_) => Err(Closed::new(code::PROTOCOL, "no hello")) },
            Err(_) => Err(busy()),
        };
        match r {
            Err(c) => close(&conn, &c),
            Ok((key, s)) => {
                if self.full(&key) { return close(&conn, &busy()) }              // others may have come in meanwhile
                let new = self.link(&key, false, conn, s);
                let (stays, waiting) = self.settle(&key, new.clone());
                if Arc::ptr_eq(&stays, &new) && !waiting { self.deliver(new) }      // else a `connect` returns it
            }
        }
    }
    /// The acceptor's side of the hello. Nothing the other side says counts before m3 is checked.
    async fn greet(&self, conn: &iroh::endpoint::Connection) -> std::result::Result<(Key, Streams), Closed> {
        let bad = |_| Closed::new(code::PROTOCOL, "bad hello");
        let no = || Closed::new(code::REFUSED, "refused");
        let me = &self.0.peer.0.id;
        let ends = Endpoints { dialer: conn.remote_id(), acceptor: self.0.ep.id() };
        let (mut tx, mut rx) = channel(conn, CX).await?;
        let (BINARY, m1) = read_frame(&mut rx, MAX_HELLO).await.map_err(bad)? else { return Err(bad(crate::hello::FrameError::Bad)) };
        let first = First::read(&m1).ok_or_else(|| Closed::new(code::PROTOCOL, "bad hello"))?;
        let Some(aps) = &self.0.config.listen else { return Err(no()) };
        if first.to != me.ed_pub || first.from == me.ed_pub || first.purpose != "app" || first.ap.as_ref().is_some_and(|a| !aps.contains(a)) { return Err(no()) }
        let key: Key = (z32(&first.from), first.ap.clone());
        if self.lower(&key.0) {
            // both of us dialled: ours stays
            let slots = self.0.slots.lock().unwrap();
            if slots.get(&key).is_some_and(|s| s.dialling > 0 || s.link.upgrade().is_some_and(|l| l.ours && l.is_open() && l.since.elapsed() < AT_ONCE)) { return Err(Closed::new(code::DUPLICATE, "duplicate")) }
        }
        if self.full(&key) { return Err(busy()) }
        let (m2, transcript) = first.answer(me, &ends);
        write_frame(&mut tx, BINARY, &m2).await.map_err(bad)?;
        let (BINARY, m3) = read_frame(&mut rx, MAX_HELLO).await.map_err(bad)? else { return Err(bad(crate::hello::FrameError::Bad)) };
        if !first.check(&transcript, &m3) { return Err(Closed::new(code::PROTOCOL, "bad hello")) }
        let app = channel(conn, APP).await?;
        Ok((key, Streams { cx: (tx, rx), app }))
    }
}
fn busy() -> Closed { Closed::new(code::BUSY, "too many connections") }
/// The next stream, which must be this channel.
async fn channel(conn: &iroh::endpoint::Connection, id: u8) -> std::result::Result<(SendStream, RecvStream), Closed> {
    let lost = || Closed::new(code::PROTOCOL, "bad hello");
    let (tx, mut rx) = conn.accept_bi().await.map_err(|_| lost())?;
    let mut b = [0u8; 1];
    rx.read_exact(&mut b).await.map_err(|_| lost())?;
    if b[0] == id { Ok((tx, rx)) } else { Err(lost()) }
}

impl Transport for Quic {
    fn name(&self) -> &'static str { "quic" }
    fn connect(&self, address: &str, ap: Option<&str>, timeout: Duration) -> Result<Arc<dyn Connection>> { Ok(self.0.rt.block_on(self.connect_async(address, ap, timeout))?) }
    fn accept(&self, within: Duration) -> Result<Option<Arc<dyn Connection>>> {
        match self.0.rt.block_on(async { timeout(within, self.accept_async()).await }) { Ok(r) => Ok(Some(r?)), Err(_) => Ok(None) }
    }
}
impl Drop for Inner {
    fn drop(&mut self) {
        self.peer.set_transport_field("q", None);
        for l in self.slots.lock().unwrap().values().filter_map(|s| s.link.upgrade()) { l.close(code::DONE, "") }
        if self.ours { let ep = self.ep.clone(); self.rt.spawn(async move { tokio::time::sleep(Duration::from_secs(3)).await; ep.close().await }); }
    }
}
