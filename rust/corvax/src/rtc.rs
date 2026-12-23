//! WebRTC DataChannels (SPEC §7) with str0m (sans-IO, pure-Rust DTLS/SRTP crypto: no OpenSSL, runs on ESP-IDF).
//! Same signalling as the JS core: {cx:"offer"|"answer"|"cand"|"busy", sid, ...} sealed messages; two negotiated
//! channels, id 0 "app" (yours) and id 1 "cx" (control: mesh queries as "K" ‖ base64url(bencode)).
//! Our candidates ride inside the SDP; theirs may trickle (c, or batched cs).
use crate::bencode::{dict, encode, Value};
use crate::conn::{code, Closed, Connection, Data, Path, RecvError, Transport};
use crate::peer::{Event, Peer};
use crate::text::{b64, unb64};
use serde_json::{json, Value as J};
use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::channel::{ChannelConfig, ChannelId};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event as RtcEvent, IceConnectionState, Input, Output, Rtc};

pub(crate) enum Cmd { Cand(String), Answer(String), Write(u8, bool, Vec<u8>), Close }

/// SDP `a=max-message-size` we offer (str0m's default), and what a peer that names none takes (RFC 8841).
const OUR_MAX: usize = 256 * 1024;
const SDP_DEFAULT_MAX: usize = 64 * 1024;
const MAX_WAITING: usize = 4 << 20;          // `send` waits while this much is queued
const MAX_UNREAD: usize = 16 << 20;          // an app that doesn't read for this long loses the connection

/// An open connection to a peer: write to its "app" channel. (`WebRtc` gives the same thing with replies, limits and
/// errors; this one, with `Event::Data`, stays for one more release.)
#[derive(Clone, Debug)]
pub struct Conn { pub address: String, tx: mpsc::Sender<Cmd> }
impl Conn {
    pub fn send_text(&self, s: &str) { let _ = self.tx.send(Cmd::Write(0, false, s.as_bytes().to_vec())); }
    pub fn send_bytes(&self, b: &[u8]) { let _ = self.tx.send(Cmd::Write(0, true, b.to_vec())); }
    pub fn close(&self) { let _ = self.tx.send(Cmd::Close); }
}

#[derive(Default)]
pub struct Rtcs {
    sessions: Mutex<HashMap<String, (String, mpsc::Sender<Cmd>)>>,   // sid -> (address, commands)
    conns: Mutex<HashMap<String, (String, mpsc::Sender<Cmd>)>>,      // address -> open connection (sid, commands)
    listen: Mutex<Option<Listen>>,                                   // a `WebRtc` that listens takes the incoming ones
    pub ips: Mutex<Vec<IpAddr>>,                                     // our addresses (host candidates); empty: found by routing
    pub accept: std::sync::atomic::AtomicBool,                       // answer offers for "app" connections
}
struct Listen { aps: Vec<String>, tx: mpsc::Sender<Arc<RtcConnection>> }
impl Rtcs {
    /// A fire-and-forget KRPC query on the control channel of an open connection to `address`.
    pub(crate) fn query(&self, address: &str, q: &str, a: Value) -> bool {
        let Some((_, tx)) = self.conns.lock().unwrap().get(address).cloned() else { return false };
        let body = encode(&dict([("t", Value::from(&crate::crypto::random::<4>()[..])), ("y", "q".into()), ("q", q.into()), ("a", a)]));
        tx.send(Cmd::Write(1, false, format!("K{}", b64(&body)).into_bytes())).is_ok()
    }
    pub(crate) fn close_all(&self) { for (_, tx) in self.sessions.lock().unwrap().values() { let _ = tx.send(Cmd::Close); } }
}

/// Our IP addresses for host candidates: the configured ones, else the route to the internet (no packet is sent), plus loopback.
fn ips(p: &Peer) -> Vec<IpAddr> {
    let set = p.0.rtc.ips.lock().unwrap().clone();
    if !set.is_empty() { return set }
    let mut out = vec![];
    if let Ok(s) = UdpSocket::bind("0.0.0.0:0") { if s.connect("8.8.8.8:80").is_ok() { if let Ok(a) = s.local_addr() { if !a.ip().is_unspecified() { out.push(a.ip()) } } } }
    out.push(IpAddr::V4(Ipv4Addr::LOCALHOST));
    out
}
fn channel(label: &str, id: u16) -> ChannelConfig { ChannelConfig { label: label.into(), negotiated: Some(id), ..Default::default() } }

fn new_rtc(p: &Peer) -> std::io::Result<(Rtc, UdpSocket, Vec<IpAddr>)> {
    let sock = UdpSocket::bind("0.0.0.0:0")?;
    let port = sock.local_addr()?.port();
    let mut rtc = Rtc::builder().set_sctp_max_buffered_amount(2 * OUR_MAX).build(Instant::now());   // room for one message of any size
    let ips = ips(p);
    for ip in &ips { if let Ok(c) = Candidate::host(SocketAddr::new(*ip, port), "udp") { rtc.add_local_candidate(c); } }
    Ok((rtc, sock, ips))
}

/// Connect to a peer (it must accept). Returns once the channels are open.
pub fn connect(p: &Peer, address: &str, timeout: Duration) -> std::io::Result<Conn> { Ok(Conn { address: address.into(), tx: dial(p, address, None, None, timeout)? }) }

fn dial(p: &Peer, address: &str, ap: Option<&str>, link: Option<Arc<Link>>, timeout: Duration) -> std::io::Result<mpsc::Sender<Cmd>> {
    let (mut rtc, sock, ips) = new_rtc(p)?;
    let mut api = rtc.sdp_api();
    let app = api.add_channel_with_config(channel("app", 0));
    let ctl = api.add_channel_with_config(channel("cx", 1));
    let (offer, pending) = api.apply().ok_or_else(|| std::io::Error::other("no offer"))?;
    let sid = b64(&crate::crypto::random::<9>());
    let (tx, rx) = mpsc::channel();
    let (ready_tx, ready_rx) = mpsc::channel();
    let mut body = json!({ "cx": "offer", "sid": sid, "sdp": offer.to_sdp_string(), "p": "app", "v": 2 });
    if let Some(ap) = ap { body["ap"] = ap.into() }
    p.0.rtc.sessions.lock().unwrap().insert(sid.clone(), (address.into(), tx.clone()));
    if let Err(e) = p.signal(address, body, None) { p.0.rtc.sessions.lock().unwrap().remove(&sid); return Err(e) }
    let (me, addr) = (p.clone(), address.to_string());
    spawn(move || run(me, addr, sid, rtc, sock, ips, app, ctl, rx, Some(pending), Some(ready_tx), link, None));
    match ready_rx.recv_timeout(timeout) {
        Ok(()) => Ok(tx),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "refused")),
        Err(mpsc::RecvTimeoutError::Timeout) => { let _ = tx.send(Cmd::Close); Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "ice-failed")) }
    }
}

/// Signalling messages for us (from Peer::on_wire).
pub(crate) fn on_signal(p: &Peer, from: &str, body: &J) {
    let sid = body.get("sid").and_then(J::as_str).unwrap_or_default().to_string();
    if sid.is_empty() || sid.len() > 24 { return }
    let mine = p.0.rtc.sessions.lock().unwrap().get(&sid).filter(|(a, _)| a == from).map(|(_, tx)| tx.clone());
    match body.get("cx").and_then(J::as_str) {
        Some("answer") => if let (Some(tx), Some(s)) = (mine, body.get("sdp").and_then(J::as_str)) { let _ = tx.send(Cmd::Answer(s.into())); },
        Some("cand") => if let Some(tx) = mine {
            let list: Vec<String> = match body.get("cs").and_then(J::as_array) {
                Some(cs) => cs.iter().take(32).filter_map(|c| c.get(0).and_then(J::as_str).map(String::from)).collect(),
                None => body.get("c").and_then(J::as_str).map(|c| vec![c.to_string()]).unwrap_or_default(),
            };
            for c in list { let _ = tx.send(Cmd::Cand(c)); }
        },
        Some("busy") => if let Some(tx) = mine { let _ = tx.send(Cmd::Close); },
        Some("offer") => if mine.is_none() {
            let (p, from, body) = (p.clone(), from.to_string(), body.clone());          // DTLS setup needs a big stack: its own thread
            spawn(move || if let Err(e) = answer(&p, &from, &sid, &body) { log::warn!("answer to {from}: {e}") });
        },
        _ => {}
    }
}

fn answer(p: &Peer, from: &str, sid: &str, body: &J) -> std::io::Result<()> {
    let purpose = body.get("p").and_then(J::as_str).unwrap_or("app");
    if purpose == "topic" || (purpose == "app" && !p.0.rtc.accept.load(std::sync::atomic::Ordering::Relaxed)) {
        return p.signal(from, json!({ "cx": "busy", "sid": sid }), None);      // topic links and unwanted calls: politely no
    }
    let ap = body.get("ap").and_then(J::as_str);
    let listen = if purpose != "app" { None } else {
        p.0.rtc.listen.lock().unwrap().as_ref().filter(|l| ap.is_none_or(|a| l.aps.iter().any(|x| x == a))).map(|l| l.tx.clone())
    };
    if ap.is_some() && purpose == "app" && listen.is_none() { return Ok(()) }     // not an app protocol of ours: ignored (SPEC §7)
    let sdp = body.get("sdp").and_then(J::as_str).unwrap_or_default();
    let offer = SdpOffer::from_sdp_string(sdp).map_err(|e| std::io::Error::other(e.to_string()))?;
    let (mut rtc, sock, ips) = new_rtc(p)?;
    let ans: SdpAnswer = rtc.sdp_api().accept_offer(offer).map_err(|e| std::io::Error::other(e.to_string()))?;
    let app = rtc.direct_api().create_data_channel(channel("app", 0));
    let ctl = rtc.direct_api().create_data_channel(channel("cx", 1));
    let (tx, rx) = mpsc::channel();
    let incoming = listen.map(|to| (RtcConnection::new(from, ap, tx.clone()), to));
    if let Some((c, _)) = &incoming { c.link.max.store(max_of(sdp), Ordering::Relaxed) }
    p.0.rtc.sessions.lock().unwrap().insert(sid.into(), (from.into(), tx));
    p.signal(from, json!({ "cx": "answer", "sid": sid, "sdp": ans.to_sdp_string() }), None)?;
    let (me, addr, sid) = (p.clone(), from.to_string(), sid.to_string());
    spawn(move || run(me, addr, sid, rtc, sock, ips, app, ctl, rx, None, None, incoming.as_ref().map(|(c, _)| c.link.clone()), incoming));
    Ok(())
}

const STACK: usize = if cfg!(debug_assertions) { 2 << 20 } else { 256 * 1024 };      // unoptimised DTLS needs much more
fn spawn(f: impl FnOnce() + Send + 'static) { std::thread::Builder::new().name("corvax-rtc".into()).stack_size(STACK).spawn(f).expect("thread"); }

/// One connection: drive str0m with the UDP socket and our commands until it closes.
#[allow(clippy::too_many_arguments)]
fn run(p: Peer, address: String, sid: String, mut rtc: Rtc, sock: UdpSocket, ips: Vec<IpAddr>, app: ChannelId, ctl: ChannelId,
       rx: mpsc::Receiver<Cmd>, mut pending: Option<SdpPendingOffer>, ready: Option<mpsc::Sender<()>>, link: Option<Arc<Link>>,
       mut incoming: Option<(Arc<RtcConnection>, mpsc::Sender<Arc<RtcConnection>>)>) {
    let port = sock.local_addr().map(|a| a.port()).unwrap_or(0);
    let (mut opened, mut announced, started) = ([false; 2], false, Instant::now());
    let mut buf = vec![0u8; 2048];
    let mut out: VecDeque<(u8, bool, Vec<u8>)> = VecDeque::new();       // what str0m has no room for yet
    let mut closing: Option<(Instant, bool)> = None;                     // (give up at, channels closed)
    'outer: loop {
        while let Ok(c) = rx.try_recv() {
            match c {
                Cmd::Cand(s) => { if let Ok(c) = Candidate::from_sdp_string(s.trim_start_matches("a=")) { rtc.add_remote_candidate(c) } }
                Cmd::Answer(s) => if let (Some(pend), Ok(a)) = (pending.take(), SdpAnswer::from_sdp_string(&s)) {
                    if let Some(l) = &link { l.max.store(max_of(&s), Ordering::Relaxed) }
                    if rtc.sdp_api().accept_answer(pend, a).is_err() { break 'outer }
                },
                Cmd::Write(ch, bin, data) => if data.len() > OUR_MAX { log::warn!("message of {} bytes dropped: over {OUR_MAX}", data.len()) } else if closing.is_none() { out.push_back((ch, bin, data)) },
                Cmd::Close if !announced => break 'outer,
                Cmd::Close => { closing.get_or_insert((Instant::now() + Duration::from_secs(2), false)); }
            }
        }
        while let Some((ch, bin, data)) = out.front() {
            let Some(mut c) = rtc.channel(if *ch == 0 { app } else { ctl }) else { break };
            match c.write(*bin, data) {
                Ok(false) => break,                                        // full: again when some of it has arrived
                r => {
                    if let Err(e) = r { log::warn!("write: {e}") }
                    if let (0, Some(l)) = (*ch, &link) { l.written(data.len()) }
                    out.pop_front();
                }
            }
        }
        if let Some((until, closed)) = closing {
            let now = Instant::now();
            if now >= until { break }
            if !closed && out.is_empty() && [app, ctl].iter().all(|c| rtc.channel(*c).map(|mut c| c.buffered_amount()).unwrap_or(0) == 0) {
                rtc.direct_api().close_data_channel(app);                  // the other side sees the channel close
                closing = Some((now + Duration::from_millis(300), true));
            }
        }
        let deadline = loop {
            match rtc.poll_output() {
                Ok(Output::Transmit(t)) => { let _ = sock.send_to(&t.contents, t.destination); }
                Ok(Output::Timeout(t)) => break t,
                Ok(Output::Event(e)) => match e {
                    RtcEvent::ChannelOpen(id, _) => {
                        if id == app { opened[0] = true } else if id == ctl { opened[1] = true }
                        if opened == [true; 2] && !announced {
                            announced = true;
                            let tx = p.0.rtc.sessions.lock().unwrap().get(&sid).map(|(_, t)| t.clone());
                            if let Some(tx) = tx {
                                p.0.rtc.conns.lock().unwrap().insert(address.clone(), (sid.clone(), tx.clone()));
                                if let Some(r) = &ready { let _ = r.send(()); }
                                else if let Some((c, to)) = incoming.take() { let _ = to.send(c); }
                                else { p.emit(Event::Open { from: address.clone(), conn: Conn { address: address.clone(), tx } }) }
                            }
                        }
                    }
                    RtcEvent::ChannelData(d) if d.id == ctl => {
                        if let Some(q) = std::str::from_utf8(&d.data).ok().and_then(|s| s.strip_prefix('K')).and_then(unb64) {
                            if let Some(r) = p.mesh_reply(&q) { if let Some(mut c) = rtc.channel(ctl) { let _ = c.write(false, format!("K{}", b64(&r)).as_bytes()); } }
                        }
                    }
                    RtcEvent::ChannelData(d) if d.id == app && link.is_some() => {
                        let m = if d.binary { Data::Binary(d.data) } else { Data::Text(String::from_utf8(d.data).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())) };
                        if !link.as_ref().unwrap().arrived(m) { break 'outer }
                    }
                    RtcEvent::ChannelData(d) if d.id == app => p.emit(Event::Data { from: address.clone(), text: (!d.binary).then(|| String::from_utf8_lossy(&d.data).into_owned()), bytes: d.data }),
                    RtcEvent::ChannelClose(_) if closing.is_none() => break 'outer,           // (our own close still has to reach them)
                    RtcEvent::IceConnectionStateChange(IceConnectionState::Disconnected) => break 'outer,
                    _ => {}
                },
                Err(e) => { log::debug!("rtc: {e}"); break 'outer }
            }
        };
        if !rtc.is_alive() || (!announced && started.elapsed() > Duration::from_secs(40)) { break }
        let wait = deadline.saturating_duration_since(Instant::now()).clamp(Duration::from_millis(1), Duration::from_millis(50));
        let _ = sock.set_read_timeout(Some(wait));
        match sock.recv_from(&mut buf) {
            Ok((n, source)) => {
                let local = if source.ip().is_loopback() { IpAddr::V4(Ipv4Addr::LOCALHOST) } else { *ips.iter().find(|i| !i.is_loopback()).unwrap_or(&ips[0]) };
                if let Ok(contents) = buf[..n].try_into() {
                    let _ = rtc.handle_input(Input::Receive(Instant::now(), Receive { proto: Protocol::Udp, source, destination: SocketAddr::new(local, port), contents }));
                }
            }
            Err(_) => { let _ = rtc.handle_input(Input::Timeout(Instant::now())); }
        }
    }
    p.0.rtc.sessions.lock().unwrap().remove(&sid);
    if announced {
        let mut conns = p.0.rtc.conns.lock().unwrap();
        if conns.get(&address).map(|(s, _)| *s == sid).unwrap_or(false) { conns.remove(&address); }      // not a newer one to the same peer
        drop(conns);
        if let Some(l) = &link { l.end(Closed::new(code::DONE, "")) } else { p.emit(Event::Closed { from: address }) }
    }
}

/// The largest message the peer behind this SDP takes, and we can send.
fn max_of(sdp: &str) -> usize {
    let n = sdp.lines().find_map(|l| l.trim().strip_prefix("a=max-message-size:")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(SDP_DEFAULT_MAX);
    if n == 0 { OUR_MAX } else { n.min(OUR_MAX) }                          // 0: no limit
}

/// What a connection's thread and its `RtcConnection` share.
struct Link { max: AtomicUsize, inbox: mpsc::Sender<Data>, unread: AtomicUsize, state: Mutex<LinkState>, change: Condvar }
#[derive(Default)]
struct LinkState { waiting: usize, closed: Option<Closed>, reason: Option<Closed> }
impl Link {
    fn arrived(&self, m: Data) -> bool {
        if self.unread.fetch_add(m.len(), Ordering::Relaxed) + m.len() > MAX_UNREAD { self.end(Closed::new(code::BUSY, "too much unread")); return false }
        self.inbox.send(m).is_ok()
    }
    fn written(&self, n: usize) { self.state.lock().unwrap().waiting -= n; self.change.notify_all() }
    /// The connection is over: with the reason we gave to `close`, if we closed it.
    fn end(&self, how: Closed) { let mut s = self.state.lock().unwrap(); if s.closed.is_none() { s.closed = Some(s.reason.take().unwrap_or(how)) } self.change.notify_all() }
}

struct RtcConnection { address: String, ap: Option<String>, tx: mpsc::Sender<Cmd>, link: Arc<Link>, inbox: Mutex<mpsc::Receiver<Data>> }
impl RtcConnection {
    fn new(address: &str, ap: Option<&str>, tx: mpsc::Sender<Cmd>) -> Arc<RtcConnection> {
        let (itx, inbox) = mpsc::channel();
        let link = Arc::new(Link { max: AtomicUsize::new(SDP_DEFAULT_MAX), inbox: itx, unread: AtomicUsize::new(0), state: Mutex::default(), change: Condvar::new() });
        Arc::new(RtcConnection { address: address.into(), ap: ap.map(String::from), tx, link, inbox: Mutex::new(inbox) })
    }
}
impl Connection for RtcConnection {
    fn address(&self) -> &str { &self.address }
    fn ap(&self) -> Option<&str> { self.ap.as_deref() }
    fn transport(&self) -> &'static str { "webrtc" }
    fn path(&self) -> Path { Path::Direct }                                // host candidates only: there is no relay client here
    fn max_message(&self) -> usize { self.link.max.load(Ordering::Relaxed) }
    fn send(&self, m: Data) -> std::io::Result<()> {
        crate::conn::check(&m, self.max_message())?;
        let mut s = self.link.state.lock().unwrap();
        loop {
            if let Some(c) = s.closed.as_ref().or(s.reason.as_ref()) { return Err(c.clone().into()) }
            if s.waiting == 0 || s.waiting + m.len() <= MAX_WAITING { break }
            s = self.link.change.wait(s).unwrap();
        }
        s.waiting += m.len();
        let (binary, bytes) = match m { Data::Text(t) => (false, t.into_bytes()), Data::Binary(b) => (true, b) };
        self.tx.send(Cmd::Write(0, binary, bytes)).map_err(|_| Closed::new(code::DONE, "").into())       // under the lock: in order
    }
    fn recv(&self, timeout: Duration) -> Result<Data, RecvError> {
        let until = Instant::now() + timeout;
        let inbox = self.inbox.lock().unwrap();
        loop {
            // the thread queues every message before it reports the end, so look at the end first
            let closed = self.link.state.lock().unwrap().closed.clone();
            let left = until.saturating_duration_since(Instant::now());
            match inbox.recv_timeout(if closed.is_some() { Duration::ZERO } else { left.min(Duration::from_millis(50)) }) {
                Ok(m) => { self.link.unread.fetch_sub(m.len(), Ordering::Relaxed); return Ok(m) }
                Err(_) => match closed { Some(c) => return Err(RecvError::Closed(c)), None if left.is_zero() => return Err(RecvError::Timeout), None => {} },
            }
        }
    }
    fn close(&self, code: u32, reason: &str) {
        self.link.state.lock().unwrap().reason.get_or_insert(Closed::new(code, reason));
        self.link.change.notify_all();
        let _ = self.tx.send(Cmd::Close);
    }
}
impl Drop for RtcConnection { fn drop(&mut self) { let _ = self.tx.send(Cmd::Close); } }

/// WebRTC behind the common connection interface (SPEC §16). The peer must be published and listening (`Peer::publish`,
/// `Peer::listen`), since offers and answers travel as its messages.
pub struct WebRtc { peer: Peer, incoming: Mutex<Option<mpsc::Receiver<Arc<RtcConnection>>>> }
impl WebRtc {
    pub fn new(peer: &Peer) -> WebRtc { WebRtc { peer: peer.clone(), incoming: Mutex::new(None) } }
    /// Take incoming connections: plain ones, and those for these app protocols. They then come out of `accept` and no
    /// longer as `Event::Open`.
    pub fn listen(&self, aps: &[&str]) {
        let (tx, rx) = mpsc::channel();
        *self.peer.0.rtc.listen.lock().unwrap() = Some(Listen { aps: aps.iter().map(|a| a.to_string()).collect(), tx });
        *self.incoming.lock().unwrap() = Some(rx);
        self.peer.accept();
    }
}
impl Transport for WebRtc {
    fn name(&self) -> &'static str { "webrtc" }
    fn connect(&self, address: &str, ap: Option<&str>, timeout: Duration) -> std::io::Result<Arc<dyn Connection>> {
        let mut c = RtcConnection::new(address, ap, mpsc::channel().0);
        let tx = dial(&self.peer, address, ap, Some(c.link.clone()), timeout)?;
        Arc::get_mut(&mut c).expect("not shared yet").tx = tx;
        Ok(c)
    }
    fn accept(&self, timeout: Duration) -> std::io::Result<Option<Arc<dyn Connection>>> {
        let rx = self.incoming.lock().unwrap();
        match rx.as_ref().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::Unsupported, "not listening"))?.recv_timeout(timeout) {
            Ok(c) => Ok(Some(c)),
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "another WebRtc took over listening")),
        }
    }
}
