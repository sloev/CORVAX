//! The test app's core: a WebSocket on 127.0.0.1 for one web page, and a QUIC connection to one CORVAX peer.
//! A test for CORVAX #29, not the bridge itself: only our own test page gets in, and only echoes come back.
#[cfg(target_os = "android")]
mod android;

use corvax::conn::{Connection, Data, Path};
use corvax::{net::Net, Identity, Peer};
use corvax_iroh::iroh::{endpoint::presets, Endpoint, SecretKey};
use corvax_iroh::{Config, Link, Quic};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{Error, Result};
use std::path::Path as File;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex as AsyncMutex;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::{http::StatusCode, protocol::WebSocketConfig, Message};

pub const AP: &str = "corvax-test/1";
pub const PAGE: &str = "https://goober-swarm.github.io";
pub const PORT: u16 = 4797;
const ANCHORS: &str = include_str!("../../../../anchors.txt");
const REPLY: Duration = Duration::from_secs(4);
/// Without a page asking for it, the connection to the peer is closed after this long.
const UNUSED: Duration = Duration::from_secs(120);
const BEAT: u64 = 60;

fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

/// CORVAX's requests to anchors, over HTTPS. Certificates are checked against built-in roots, as Android's own store
/// can't be read from Rust without extra Java code.
struct Https { http: reqwest::Client, rt: tokio::runtime::Handle }
impl Https {
    #[allow(deprecated)]            // the ring provider: the one iroh brings already
    fn new() -> Result<Self> {
        let roots = rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let tls = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions().map_err(Error::other)?.with_root_certificates(roots).with_no_client_auth();
        Ok(Https { http: reqwest::Client::builder().tls_backend_preconfigured(tls).build().map_err(Error::other)?, rt: tokio::runtime::Handle::current() })
    }
}
impl Net for Https {
    fn post(&self, url: &str, body: &[u8], within: Duration) -> Result<Vec<u8>> {
        self.rt.block_on(async {
            let r = self.http.post(url).header("content-type", "text/plain").body(body.to_vec()).timeout(within).send().await.map_err(Error::other)?;
            if !r.status().is_success() { return Err(Error::other(format!("HTTP {}", r.status()))) }
            Ok(r.bytes().await.map_err(Error::other)?.to_vec())
        })
    }
}

/// 32 random bytes, made once and kept in `dir`.
fn secret(dir: &File, name: &str) -> Result<[u8; 32]> {
    let f = dir.join(name);
    if let Ok(b) = std::fs::read(&f) { if let Ok(k) = b.try_into() { return Ok(k) } }
    let k: [u8; 32] = corvax::crypto::random();
    std::fs::create_dir_all(dir)?;
    std::fs::write(&f, k)?;
    #[cfg(unix)]
    std::fs::set_permissions(&f, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    Ok(k)
}

/// A CORVAX peer with the key kept in `dir`. It hasn't talked to an anchor yet: see `join`.
pub fn peer(dir: &File) -> Result<Peer> { Ok(Peer::new(Identity::new(secret(dir, "seed")?), Arc::new(Https::new()?)).0) }
pub async fn join(p: &Peer) -> usize { let p = p.clone(); tokio::task::spawn_blocking(move || p.join(ANCHORS)).await.unwrap_or(0) }

/// The peer at home: it sends back what it gets.
pub async fn echo(dir: &File) -> Result<(Peer, Quic)> {
    let p = peer(dir)?;
    if join(&p).await == 0 { return Err(Error::other("no CORVAX anchor answers")) }
    let q = Quic::start(&p, secret(dir, "endpoint")?, Config { listen: Some(vec![AP.into()]), ..Default::default() }).await?;
    let me = p.clone();
    tokio::task::spawn_blocking(move || me.publish(None)).await.map_err(Error::other)??;
    let accept = q.clone();
    tokio::spawn(async move {
        while let Ok(l) = accept.accept_async().await {
            println!("connected: {}", l.address());
            tokio::spawn(async move {
                while let Ok(m) = l.recv_async().await { if l.send_async(m).await.is_err() { break } }
                println!("gone: {}", l.address());
            });
        }
    });
    Ok((p, q))
}

/// What the app shows, and what a report holds.
struct Seen { log: VecDeque<String>, beat: u64, since: u64, longest_sleep: u64, networks: u32 }

pub struct Node {
    peer: Peer,
    ep: Endpoint,
    quic: Quic,
    link: AsyncMutex<Option<(String, Arc<Link>)>>,
    used: Mutex<Instant>,
    joined: Mutex<bool>,
    seen: Mutex<Seen>,
    dir: std::path::PathBuf,
}

impl Node {
    /// Start, and listen for the page on `port`. Works without internet: the anchors are asked when needed.
    pub async fn start(dir: &File, port: u16) -> Result<Arc<Node>> {
        let p = peer(dir)?;
        // an endpoint of our own instead of `Quic::start`: on Android only the app hears about network changes
        let ep = Endpoint::builder(presets::N0).secret_key(SecretKey::from_bytes(&secret(dir, "endpoint")?)).bind().await.map_err(Error::other)?;
        let quic = Quic::on(&p, ep.clone(), Config::default());
        let log = std::fs::read_to_string(dir.join("log.txt")).unwrap_or_default().lines().map(String::from).collect();
        let n = Arc::new(Node { peer: p, ep, quic, link: AsyncMutex::default(), used: Mutex::new(Instant::now()), joined: Mutex::new(false),
            seen: Mutex::new(Seen { log, beat: now(), since: now(), longest_sleep: 0, networks: 0 }), dir: dir.into() });
        let listener = TcpListener::bind(("127.0.0.1", port)).await?;
        n.note("started");
        let me = n.clone();
        tokio::spawn(async move {
            loop { match listener.accept().await {
                Ok((s, _)) => { tokio::spawn(me.clone().page(s, port)); }
                Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
            } }
        });
        let me = n.clone();
        tokio::spawn(async move { loop { tokio::time::sleep(Duration::from_secs(BEAT)).await; me.tick().await } });
        Ok(n)
    }

    /// Add a line to the log. It survives a restart, so that a night can be read back in the morning.
    pub fn note(&self, what: &str) {
        let mut s = self.seen.lock().unwrap();
        s.log.push_back(format!("{} {what}", now()));
        while s.log.len() > 400 { s.log.pop_front(); }
        let _ = std::fs::write(self.dir.join("log.txt"), s.log.iter().map(|l| format!("{l}\n")).collect::<String>());
    }

    /// Once a minute. A long time since the last one means that the phone had put us to sleep.
    async fn tick(&self) {
        let slept = {
            let mut s = self.seen.lock().unwrap();
            let gap = now().saturating_sub(s.beat).saturating_sub(BEAT);
            s.beat = now();
            s.longest_sleep = s.longest_sleep.max(gap);
            gap
        };
        if slept > 300 { self.note(&format!("slept {} min", slept / 60)) }
        if self.used.lock().unwrap().elapsed() > UNUSED && self.link.lock().await.take().is_some() { self.note("closed the unused connection") }
    }

    pub async fn network_changed(&self, what: &str) {
        self.seen.lock().unwrap().networks += 1;
        self.note(&format!("network: {what}"));
        self.ep.network_change().await;
    }

    pub fn status(&self) -> Value {
        let link = self.link.try_lock().ok().and_then(|l| l.as_ref().map(|(a, l)| json!({ "peer": a, "open": l.is_open(), "path": path(l), "ms": l.rtt().map(|d| d.as_millis() as u64) })));
        let s = self.seen.lock().unwrap();
        json!({ "t": "status", "version": env!("CARGO_PKG_VERSION"), "address": self.peer.address(), "link": link, "upSeconds": now().saturating_sub(s.since),
            "longestSleep": s.longest_sleep, "networks": s.networks, "log": s.log.iter().rev().take(60).collect::<Vec<_>>() })
    }

    /// The open connection to `address`, or a new one.
    async fn link(&self, address: &str) -> Result<Arc<Link>> {
        let mut held = self.link.lock().await;
        if let Some((a, l)) = held.as_ref() { if a == address && l.is_open() { return Ok(l.clone()) } }
        *held = None;
        if !*self.joined.lock().unwrap() {
            if join(&self.peer).await == 0 { return Err(Error::other("no CORVAX anchor answers")) }
            *self.joined.lock().unwrap() = true;
        }
        let t = Instant::now();
        match self.quic.connect_async(address, Some(AP), Duration::from_secs(20)).await {
            Ok(l) => { self.note(&format!("connected in {} ms, {}", t.elapsed().as_millis(), path(&l))); *held = Some((address.into(), l.clone())); Ok(l) }
            Err(e) => { self.note(&format!("couldn't connect: {e}")); Err(e) }
        }
    }

    /// Send `n` to the peer and wait for it to come back.
    async fn ping(&self, address: &str, n: u64) -> Value {
        *self.used.lock().unwrap() = Instant::now();
        let t = Instant::now();
        let r = async {
            let l = self.link(address).await?;
            let sent = n.to_string();
            let back = timeout(REPLY, async {
                l.send_async(sent.as_str().into()).await?;
                loop { match l.recv_async().await { Ok(Data::Text(s)) if s == sent => return Ok(()), Ok(_) => {}, Err(c) => return Err(Error::from(c)) } }
            }).await.unwrap_or_else(|_| Err(Error::other("no reply")));
            match back {
                Ok(()) => Ok(l),
                Err(e) => {
                    // start afresh next time: the connection may be one that the network change has cut
                    let mut held = self.link.lock().await;
                    if held.as_ref().is_some_and(|(_, h)| Arc::ptr_eq(h, &l)) { *held = None; self.note(&format!("lost the connection: {e}")) }
                    Err(e)
                }
            }
        }.await;
        match r {
            Ok(l) => json!({ "t": "pong", "n": n, "ok": true, "ms": t.elapsed().as_millis() as u64, "path": path(&l) }),
            Err(e) => json!({ "t": "pong", "n": n, "ok": false, "ms": t.elapsed().as_millis() as u64, "error": e.to_string() }),
        }
    }

    /// One page. Refused unless the browser says that it is our test page, and asks for this machine by its number.
    async fn page(self: Arc<Self>, s: TcpStream, port: u16) {
        #[allow(clippy::result_large_err)]              // tungstenite's own type
        let check = |q: &Request, r: Response| {
            let h = |k: &str| q.headers().get(k).and_then(|v| v.to_str().ok()).unwrap_or("");
            if h("origin") == PAGE && h("host") == format!("127.0.0.1:{port}") { return Ok(r) }
            let mut no = ErrorResponse::new(None);
            *no.status_mut() = StatusCode::FORBIDDEN;
            Err(no)
        };
        let limits = WebSocketConfig::default().max_message_size(Some(4096)).max_frame_size(Some(4096));
        let Ok(Ok(ws)) = timeout(Duration::from_secs(5), tokio_tungstenite::accept_hdr_async_with_config(s, check, Some(limits))).await else { return };
        self.note("the page connected");
        let (mut tx, mut rx) = ws.split();
        while let Some(Ok(m)) = rx.next().await {
            let Message::Text(m) = m else { if m.is_close() { break } else { continue } };
            let Ok(q) = serde_json::from_str::<Value>(&m) else { continue };
            let answer = match q["t"].as_str() {
                Some("echo") => q,
                Some("status") => self.status(),
                Some("ping") => self.ping(q["to"].as_str().unwrap_or(""), q["n"].as_u64().unwrap_or(0)).await,
                _ => continue,
            };
            if tx.send(Message::text(answer.to_string())).await.is_err() { break }
        }
        self.note("the page left");
    }
}
fn path(l: &Link) -> &'static str { match l.path() { Path::Relayed => "relayed", _ => "direct" } }
