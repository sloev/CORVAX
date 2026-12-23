//! Rooms: messages to everyone in a topic (SPEC §16). iroh-gossip carries them, presence records (SPEC §6) say who is
//! there, and every message is signed by its sender's CORVAX key and checked here before the app sees it.
use crate::quic::Quic;
use corvax::bencode::{decode, dict, encode, Value};
use corvax::conn::RecvError;
use corvax::crypto::{random, verify, Identity};
use corvax::peer::now_ms;
use corvax::text::z32;
use corvax::topic::{find, publish, topic_id, Record, LEASE_MS};
use corvax::{conn::Closed, Peer};
use futures_lite::StreamExt;
use iroh_gossip::{Event, GossipReceiver, GossipSender};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Error, ErrorKind, Result};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, watch, Mutex as AsyncMutex};
use tokio::task::JoinHandle;

/// The largest message that can be sent to a room.
pub const MAX_ROOM_MESSAGE: usize = 16 * 1024;
/// With the signature, the sender and what iroh-gossip adds. The same on every peer, or messages get lost.
pub(crate) const MAX_WIRE: usize = MAX_ROOM_MESSAGE + 1024;
/// How far a message's time may be from ours: it may be this old, or our clocks may differ this much.
const MAX_AGE: u64 = 300_000;
const MINUTE: u64 = 60_000;
const PER_MINUTE: usize = 30;
const MAX_SENDERS: usize = 4096;
const MAX_SEEN: usize = 50_000;
/// Messages that wait for the app.
const QUEUE: usize = 256;
const ASK: Duration = Duration::from_secs(8);
const RENEW: Duration = Duration::from_millis(LEASE_MS / 2);
/// Members to connect to at a time: iroh-gossip needs one that works, and finds the others through it.
const TRY: usize = 8;

/// A message to a room, from the CORVAX address that signed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message { pub from: String, pub id: [u8; 16], pub ts: u64, pub body: Vec<u8> }

/// How many incoming messages were dropped, and why.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dropped {
    /// Malformed, or not signed by the address they name for this very room.
    pub forged: u64,
    /// More than 5 minutes old, or from the future.
    pub old: u64,
    pub large: u64,
    /// Over 30 a minute from one sender.
    pub fast: u64,
    pub repeated: u64,
    /// The app didn't read in time.
    pub unread: u64,
}
#[derive(Debug, Clone, Copy, PartialEq)]
enum Why { Forged, Old, Large, Fast, Repeated }

fn signed(t: &[u8; 32], from: &[u8; 32], id: &[u8; 16], ts: u64, body: &[u8]) -> Vec<u8> {
    let f = dict([("b", Value::from(body)), ("f", Value::from(&from[..])), ("i", Value::from(&id[..])), ("t", Value::from(&t[..])), ("ts", Value::Int(ts as i64))]);
    [b"cx-gm".as_slice(), &encode(&f)].concat()
}
fn make(me: &Identity, t: &[u8; 32], id: &[u8; 16], ts: u64, body: &[u8]) -> Vec<u8> {
    let sig = me.sign(&signed(t, &me.ed_pub, id, ts, body));
    encode(&dict([("b", Value::from(body)), ("f", Value::from(&me.ed_pub[..])), ("i", Value::from(&id[..])), ("s", Value::from(&sig[..])), ("ts", Value::Int(ts as i64))]))
}

/// What decides whether an incoming message counts.
struct Gate { t: [u8; 32], senders: HashMap<[u8; 32], VecDeque<u64>>, seen: HashSet<([u8; 32], [u8; 16])>, order: VecDeque<(u64, [u8; 32], [u8; 16])> }
impl Gate {
    fn new(t: [u8; 32]) -> Gate { Gate { t, senders: HashMap::new(), seen: HashSet::new(), order: VecDeque::new() } }
    /// Room for one more message from this sender in the last minute?
    fn pace(&mut self, from: [u8; 32], now: u64) -> bool {
        if !self.senders.contains_key(&from) && self.senders.len() >= MAX_SENDERS {
            self.senders.retain(|_, q| q.back().is_some_and(|x| x + MINUTE > now));
            if self.senders.len() >= MAX_SENDERS { return false }
        }
        let q = self.senders.entry(from).or_default();
        while q.front().is_some_and(|x| x + MINUTE <= now) { q.pop_front(); }
        if q.len() >= PER_MINUTE { return false }
        q.push_back(now);
        true
    }
    fn check(&mut self, wire: &[u8], now: u64) -> std::result::Result<Message, Why> {
        let m = decode(wire).ok_or(Why::Forged)?;
        let part = |k: &str| m.get(k).and_then(Value::bytes).ok_or(Why::Forged);
        let body = part("b")?;
        let from: [u8; 32] = part("f")?.try_into().map_err(|_| Why::Forged)?;
        let id: [u8; 16] = part("i")?.try_into().map_err(|_| Why::Forged)?;
        let ts = m.get("ts").and_then(Value::int).and_then(|i| u64::try_from(i).ok()).ok_or(Why::Forged)?;
        if body.is_empty() { return Err(Why::Forged) }
        if body.len() > MAX_ROOM_MESSAGE { return Err(Why::Large) }
        if ts.abs_diff(now) > MAX_AGE { return Err(Why::Old) }
        // remembered for as long as a message can be new enough, so a repeated one is always known
        while self.order.front().is_some_and(|x| x.0 + 2 * MAX_AGE < now) || self.order.len() > MAX_SEEN { let (_, f, i) = self.order.pop_front().unwrap(); self.seen.remove(&(f, i)); }
        if self.seen.contains(&(from, id)) { return Err(Why::Repeated) }
        if !verify(&from, part("s")?, &signed(&self.t, &from, &id, ts, body)) { return Err(Why::Forged) }
        if !self.pace(from, now) { return Err(Why::Fast) }           // only now: nobody can use up someone else's share
        self.seen.insert((from, id));
        self.order.push_back((now, from, id));
        Ok(Message { from: z32(&from), id, ts, body: body.to_vec() })
    }
}

#[derive(Default)]
struct State { dropped: Mutex<Dropped>, members: Mutex<Vec<String>>, neighbors: watch::Sender<usize>, seq: AtomicU64 }

/// Everyone who joined the same topic name. Messages are signed, not secret: any member can read them, and joining
/// only takes the name. There is no history, and no guarantee that everyone gets everything. Dropping it leaves.
pub struct Room {
    quic: Quic,
    t: [u8; 32],
    out: GossipSender,
    own: Mutex<Gate>,             // our own pace, so that others don't have to drop our messages
    inbox: AsyncMutex<mpsc::Receiver<Message>>,
    state: Arc<State>,
    stop: watch::Sender<bool>,
    task: Option<JoinHandle<()>>,
}

impl Room {
    pub(crate) async fn join(quic: Quic, name: &str) -> Result<Room> {
        let t = topic_id(name).ok_or_else(|| Error::new(ErrorKind::InvalidInput, "a topic name has 1 to 200 bytes"))?;
        let (out, events) = quic.0.gossip.subscribe(t.into(), vec![]).await.map_err(Error::other)?.split();
        let (tx, inbox) = mpsc::channel(QUEUE);
        let state = Arc::new(State::default());
        let stop = watch::Sender::new(false);
        let task = quic.0.rt.spawn(run(quic.clone(), t, out.clone(), events, tx, state.clone(), stop.subscribe()));
        Ok(Room { quic, t, out, own: Mutex::new(Gate::new(t)), inbox: AsyncMutex::new(inbox), state, stop, task: Some(task) })
    }
    /// Send to everyone here now, `MAX_ROOM_MESSAGE` bytes at most and 30 messages a minute. With nobody connected
    /// (see `joined`), nobody gets it.
    pub async fn send_async(&self, body: &[u8]) -> Result<()> {
        if body.is_empty() || body.len() > MAX_ROOM_MESSAGE { return Err(Error::new(ErrorKind::InvalidInput, format!("a room message has 1 to {MAX_ROOM_MESSAGE} bytes, not {}", body.len()))) }
        let (me, now) = (&self.quic.0.peer.0.id, now_ms());
        if !self.own.lock().unwrap().pace(me.ed_pub, now) { return Err(Error::new(ErrorKind::WouldBlock, "over 30 messages in a minute")) }
        self.out.broadcast(make(me, &self.t, &random(), now, body).into()).await.map_err(Error::other)
    }
    /// The next message from someone else. None: the endpoint was shut down.
    pub async fn recv_async(&self) -> Option<Message> { self.inbox.lock().await.recv().await }
    /// Wait until we are connected to at least one other member.
    pub async fn joined_async(&self) { let _ = self.state.neighbors.subscribe().wait_for(|n| *n > 0).await; }
    /// Leave, and tell the anchors. Dropping the room does the same in the background.
    pub async fn leave_async(mut self) {
        self.stop.send_replace(true);
        if let Some(t) = self.task.take() { let _ = t.await; }
    }

    pub fn send(&self, body: &[u8]) -> Result<()> { self.quic.0.rt.block_on(self.send_async(body)) }
    pub fn recv(&self, timeout: Duration) -> std::result::Result<Message, RecvError> {
        match self.quic.0.rt.block_on(async { tokio::time::timeout(timeout, self.recv_async()).await }) {
            Ok(Some(m)) => Ok(m),
            Ok(None) => Err(RecvError::Closed(Closed::new(0, "shut down"))),
            Err(_) => Err(RecvError::Timeout),
        }
    }
    /// Wait until we are connected to at least one other member. False: not in time.
    pub fn joined(&self, timeout: Duration) -> bool { self.quic.0.rt.block_on(async { tokio::time::timeout(timeout, self.joined_async()).await.is_ok() }) }
    pub fn leave(self) { let rt = self.quic.0.rt.clone(); rt.block_on(self.leave_async()) }

    /// Members we are connected to directly. The others get messages through them.
    pub fn neighbors(&self) -> usize { *self.state.neighbors.borrow() }
    /// The addresses that the anchors listed when we last asked, at most 256. They renew every 5 minutes.
    pub fn members(&self) -> Vec<String> { self.state.members.lock().unwrap().clone() }
    pub fn dropped(&self) -> Dropped { *self.state.dropped.lock().unwrap() }
}
impl Drop for Room { fn drop(&mut self) { self.stop.send_replace(true); } }

async fn run(quic: Quic, t: [u8; 32], out: GossipSender, mut events: GossipReceiver, tx: mpsc::Sender<Message>, state: Arc<State>, mut stop: watch::Receiver<bool>) {
    let me = quic.0.peer.0.id.ed_pub;
    let presence = tokio::spawn(presence(quic.clone(), t, out, state.clone()));
    let mut gate = Gate::new(t);
    loop {
        let e = tokio::select! {
            _ = async { let _ = stop.wait_for(|s| *s).await; } => break,
            e = events.next() => e,
        };
        match e {
            Some(Ok(Event::Received(m))) => match gate.check(&m.content, now_ms()) {
                Ok(m) if m.from == z32(&me) => {}
                Ok(m) => if tx.try_send(m).is_err() { state.dropped.lock().unwrap().unread += 1 },
                Err(why) => {
                    let mut d = state.dropped.lock().unwrap();
                    *match why { Why::Forged => &mut d.forged, Why::Old => &mut d.old, Why::Large => &mut d.large, Why::Fast => &mut d.fast, Why::Repeated => &mut d.repeated } += 1;
                }
            },
            Some(Ok(Event::NeighborUp(_) | Event::NeighborDown(_))) => { state.neighbors.send_replace(events.neighbors().count()); }
            Some(Ok(Event::Lagged)) => state.dropped.lock().unwrap().unread += 1,
            Some(Ok(_)) => {}
            Some(Err(_)) | None => break,
        }
    }
    presence.abort();
    drop(events);
    let _ = presence.await;
    if state.seq.load(Relaxed) > 0 { announce(&quic.0.peer, t, &state, 0).await }
}

/// Our own record at the anchors, valid for `lease` ms. 0 takes it away.
async fn announce(peer: &Peer, t: [u8; 32], state: &Arc<State>, lease: u64) {
    let now = now_ms();
    let seq = now.max(state.seq.load(Relaxed) + 1);
    state.seq.store(seq, Relaxed);
    let r = Record::by(&peer.0.id, t, seq, now + lease);
    ask(peer, move |p, url| { if let Err(e) = publish(&*p.0.net, url, std::slice::from_ref(&r), ASK) { log::debug!("presence at {url}: {e}") } }).await;
}
/// The same question to our anchors, all at once.
async fn ask<R: Send + 'static>(peer: &Peer, f: impl Fn(&Peer, &str) -> R + Send + Sync + 'static) -> Vec<R> {
    let f = Arc::new(f);
    let urls: Vec<String> = peer.0.anchors.lock().unwrap().iter().take(4).map(|a| a.url()).collect();
    let going: Vec<_> = urls.into_iter().map(|u| { let (p, f) = (peer.clone(), f.clone()); tokio::task::spawn_blocking(move || f(&p, &u)) }).collect();
    let mut r = vec![];
    for g in going { if let Ok(x) = g.await { r.push(x) } }
    r
}

/// Stay listed, and find the others: often while we are alone, then as often as we renew. That also joins two halves
/// of a room that lost each other.
async fn presence(quic: Quic, t: [u8; 32], out: GossipSender, state: Arc<State>) {
    let peer = &quic.0.peer;
    let mut wait = Duration::from_secs(1);
    let mut renewed: Option<tokio::time::Instant> = None;
    let mut neighbors = state.neighbors.subscribe();
    loop {
        // a peer that nobody can connect to isn't listed, but can still take part
        if quic.listens() && renewed.is_none_or(|r| r.elapsed() >= RENEW) { announce(peer, t, &state, LEASE_MS).await; renewed = Some(tokio::time::Instant::now()) }
        let mut found: Vec<[u8; 32]> = ask(peer, move |p, url| find(&*p.0.net, url, &[t], now_ms(), ASK).unwrap_or_default()).await.into_iter().flatten().map(|r| r.k).filter(|k| *k != peer.0.id.ed_pub).collect();
        found.sort_unstable();
        found.dedup();
        found.truncate(MAX_SENDERS);
        *state.members.lock().unwrap() = found.iter().take(256).map(|k| z32(k)).collect();
        let alone = *neighbors.borrow() == 0;
        let mut some: Vec<([u8; 8], String)> = found.iter().map(|k| (random(), z32(k))).collect();
        some.sort_unstable();
        let mut dials = tokio::task::JoinSet::new();
        for (_, a) in some.into_iter().take(TRY) { let q = quic.clone(); dials.spawn(async move { q.endpoint(&a, alone && wait > Duration::from_secs(2)).await }); }
        while let Some(r) = dials.join_next().await { if let Ok(Ok(e)) = r { if out.join_peers(vec![e]).await.is_err() { return } } }
        let sleep = if *neighbors.borrow() > 0 { RENEW } else { wait };
        wait = (wait * 2).min(Duration::from_secs(60));
        tokio::select! {
            _ = tokio::time::sleep(sleep) => {}
            // the last one left: look again soon
            _ = async { let _ = neighbors.wait_for(|n| *n > 0).await; let _ = neighbors.wait_for(|n| *n == 0).await; } => { wait = Duration::from_secs(1); tokio::time::sleep(wait).await }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: u64 = 1_800_000_000_000;

    #[test]
    fn the_example_in_the_spec() {
        use corvax::text::hex;
        let t = topic_id("lobby").unwrap();
        let m = make(&Identity::new([1; 32]), &t, &[7; 16], 1_800_000_000_000, b"hi");
        let block = include_str!("../../../SPEC.md").split("### Rooms").nth(1).unwrap().split("```").nth(3).unwrap();
        let words: String = block.split_whitespace().collect();
        assert_eq!(words, format!("topicid{}message{}", hex(&t), hex(&m)));
    }

    #[test]
    fn each_kind_of_bad_message_is_dropped() {
        let (me, eve, t) = (Identity::new([1; 32]), Identity::new([2; 32]), [9; 32]);
        let mut g = Gate::new(t);
        let good = make(&me, &t, &[1; 16], NOW, b"hello");
        assert_eq!(g.check(&good, NOW).unwrap(), Message { from: me.address(), id: [1; 16], ts: NOW, body: b"hello".to_vec() });
        assert_eq!(g.check(&good, NOW), Err(Why::Repeated));
        assert_eq!(g.check(&make(&me, &[8; 32], &[2; 16], NOW, b"hello"), NOW), Err(Why::Forged), "from another room");
        assert_eq!(g.check(b"junk", NOW), Err(Why::Forged));
        // eve signs, but names me; or changes what I signed
        for (k, v) in [("f", Value::from(&me.ed_pub[..])), ("b", Value::from(&b"other"[..])), ("i", Value::from(&[7u8; 16][..])), ("ts", Value::Int(NOW as i64 + 1))] {
            let Some(Value::Dict(mut m)) = decode(&make(if k == "f" { &eve } else { &me }, &t, &[3; 16], NOW, b"hello")) else { panic!() };
            m.insert(k.as_bytes().to_vec(), v);
            assert_eq!(g.check(&encode(&Value::Dict(m)), NOW), Err(Why::Forged), "{k}");
        }
        assert_eq!(g.check(&make(&me, &t, &[4; 16], NOW - MAX_AGE - 1, b"x"), NOW), Err(Why::Old));
        assert_eq!(g.check(&make(&me, &t, &[4; 16], NOW + MAX_AGE + 1, b"x"), NOW), Err(Why::Old));
        assert!(g.check(&make(&me, &t, &[4; 16], NOW - MAX_AGE, &[0; MAX_ROOM_MESSAGE]), NOW).is_ok());
        assert_eq!(g.check(&make(&me, &t, &[5; 16], NOW, &[0; MAX_ROOM_MESSAGE + 1]), NOW), Err(Why::Large));
    }

    #[test]
    fn a_repeated_message_is_known_until_it_is_too_old() {
        let (me, t) = (Identity::new([1; 32]), [9; 32]);
        let mut g = Gate::new(t);
        let early = make(&me, &t, &[1; 16], NOW + MAX_AGE, b"from a clock that runs ahead");
        assert!(g.check(&early, NOW).is_ok());
        for now in (NOW..=NOW + 2 * MAX_AGE).step_by(30_000) { assert_eq!(g.check(&early, now), Err(Why::Repeated)) }
        assert_eq!(g.check(&early, NOW + 2 * MAX_AGE + 1), Err(Why::Old));
    }

    #[test]
    fn each_sender_has_a_pace_of_its_own() {
        let (me, eve, t) = (Identity::new([1; 32]), Identity::new([2; 32]), [9; 32]);
        let mut g = Gate::new(t);
        for i in 0..PER_MINUTE as u8 { assert!(g.check(&make(&eve, &t, &[i; 16], NOW, b"x"), NOW).is_ok()) }
        assert_eq!(g.check(&make(&eve, &t, &[99; 16], NOW, b"x"), NOW), Err(Why::Fast));
        assert!(g.check(&make(&me, &t, &[1; 16], NOW, b"x"), NOW).is_ok());
        assert!(g.check(&make(&eve, &t, &[100; 16], NOW, b"x"), NOW + MINUTE).is_ok(), "a minute later");
    }
}
