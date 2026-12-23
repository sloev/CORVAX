//! One open connection: the tasks that move frames, and the handle an app holds.
use crate::hello::{read_frame, write_frame, FrameError, BINARY, TEXT};
use corvax::conn::{check, code, Closed, Connection, Data, Path, RecvError, MAX_MESSAGE};
use corvax::text::{b64, unb64};
use corvax::Peer;
use iroh::endpoint::{ConnectionError, RecvStream, SendStream, VarInt};
use std::io::Result;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch, Mutex as AsyncMutex, OwnedSemaphorePermit, Semaphore};

const FLUSH: Duration = Duration::from_secs(2);
const TICK: Duration = Duration::from_secs(5);
const MAX_CONTROL: usize = 64 * 1024;

pub(crate) struct Streams { pub cx: (SendStream, RecvStream), pub app: (SendStream, RecvStream) }
/// Bytes that may wait: to be sent, and to be read by the app. More makes the sender wait.
#[derive(Clone, Copy)]
pub(crate) struct Limits { pub waiting: usize, pub idle: Option<Duration> }

/// A QUIC connection to a CORVAX peer. The blocking calls are those of `corvax::Connection`; async code uses
/// `send_async` and `recv_async` instead, since the blocking ones may not run on an async runtime's thread.
pub struct Link {
    address: String,
    ap: Option<String>,
    /// We dialled it, or they did.
    pub(crate) ours: bool,
    pub(crate) since: Instant,
    conn: iroh::endpoint::Connection,
    out: mpsc::UnboundedSender<Queued>,
    room: Arc<Semaphore>,
    inbox: AsyncMutex<mpsc::UnboundedReceiver<Queued>>,
    state: Arc<State>,
    rt: Handle,
    _own: Option<Arc<Own>>,
}
/// The runtime that `Quic::bind` made. It runs while the `Quic` or one of its connections is there.
pub(crate) struct Own(pub Option<tokio::runtime::Runtime>);
impl Drop for Own { fn drop(&mut self) { if let Some(rt) = self.0.take() { rt.shutdown_background() } } }
/// `stop`: no more messages from us. `asked`: how our app wants it to end. `ended`: how it did.
struct State { stop: watch::Sender<bool>, asked: Mutex<Option<Closed>>, ended: watch::Sender<Option<Closed>>, used: Mutex<Instant> }
impl State {
    fn ask(&self, c: Closed) { self.asked.lock().unwrap().get_or_insert(c); self.stop.send_replace(true); }
    fn why(&self) -> Closed { self.ended.borrow().clone().or_else(|| self.asked.lock().unwrap().clone()).unwrap_or_else(|| Closed::new(code::DONE, "closing")) }
    fn touch(&self) { *self.used.lock().unwrap() = Instant::now() }
}
/// How the other side, or the network, ended a connection.
pub(crate) fn why(e: &ConnectionError) -> Closed {
    match e {
        ConnectionError::ApplicationClosed(c) => {
            let n = c.error_code.into_inner();
            Closed::new(if n <= code::BUSY as u64 { n as u32 } else { code::DONE }, &String::from_utf8_lossy(&c.reason))
        }
        ConnectionError::TimedOut => Closed::new(code::DONE, "lost"),
        other => Closed::new(code::DONE, &other.to_string()),
    }
}
pub(crate) fn close(conn: &iroh::endpoint::Connection, c: &Closed) { conn.close(VarInt::from_u32(c.code), c.reason.as_bytes()) }

impl Link {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start(peer: Peer, address: String, ap: Option<String>, ours: bool, conn: iroh::endpoint::Connection, s: Streams, limits: Limits, rt: Handle, own: Option<Arc<Own>>) -> Arc<Link> {
        let (out, out_rx) = mpsc::unbounded_channel();
        let (in_tx, inbox) = mpsc::unbounded_channel();
        let state = Arc::new(State { stop: watch::Sender::new(false), asked: Mutex::default(), ended: watch::Sender::new(None), used: Mutex::new(Instant::now()) });
        rt.spawn(run(peer, conn.clone(), s, state.clone(), out_rx, in_tx, limits));
        Arc::new(Link { address, ap, ours, since: Instant::now(), conn, out, room: Arc::new(Semaphore::new(limits.waiting)), inbox: AsyncMutex::new(inbox), state, rt, _own: own })
    }
    /// Neither side has closed it, as far as we know.
    pub fn is_open(&self) -> bool { !*self.state.stop.borrow() && self.conn.close_reason().is_none() }

    pub async fn send_async(&self, m: Data) -> Result<()> {
        check(&m, MAX_MESSAGE)?;
        let mut stop = self.state.stop.subscribe();
        let permit = tokio::select! {
            biased;
            _ = stopped(&mut stop) => return Err(self.state.why().into()),
            p = self.room.clone().acquire_many_owned(m.len() as u32) => p.expect("never closed"),
        };
        self.state.touch();
        self.out.send((m, permit)).map_err(|_| self.state.why().into())
    }
    /// The next message, or how the connection ended. Safe to cancel: no message is lost.
    pub async fn recv_async(&self) -> std::result::Result<Data, Closed> {
        let got = self.inbox.lock().await.recv().await;
        match got {
            Some((m, _permit)) => Ok(m),
            None => Err(self.closed_async().await),        // the queue ends when the connection does
        }
    }
    /// Bytes that arrived from the network so far, the transport's own packets included. After a change of network, a
    /// connection for which this stands still is probably dead, long before it times out.
    pub fn received(&self) -> u64 { self.conn.stats().udp_rx.bytes }
    /// How it ended, once it has.
    pub async fn closed_async(&self) -> Closed {
        match self.state.ended.subscribe().wait_for(Option::is_some).await { Ok(c) => c.clone().unwrap(), Err(_) => Closed::new(code::DONE, "") }
    }
}
impl Connection for Link {
    fn address(&self) -> &str { &self.address }
    fn ap(&self) -> Option<&str> { self.ap.as_deref() }
    fn transport(&self) -> &'static str { "quic" }
    fn path(&self) -> Path { if self.conn.paths().iter().any(|p| p.is_selected() && p.is_relay()) { Path::Relayed } else { Path::Direct } }
    fn rtt(&self) -> Option<Duration> { self.conn.paths().iter().find(|p| p.is_selected()).map(|p| p.rtt()) }
    fn max_message(&self) -> usize { MAX_MESSAGE }
    fn send(&self, m: Data) -> Result<()> { self.rt.block_on(self.send_async(m)) }
    fn recv(&self, timeout: Duration) -> std::result::Result<Data, RecvError> {
        self.rt.block_on(async { tokio::time::timeout(timeout, self.recv_async()).await }).map_err(|_| RecvError::Timeout)?.map_err(RecvError::Closed)
    }
    fn close(&self, code: u32, reason: &str) { self.state.ask(Closed::new(code, reason)) }
}
impl Drop for Link { fn drop(&mut self) { self.state.ask(Closed::new(code::DONE, "")) } }
impl std::fmt::Debug for Link { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.debug_struct("Link").field("address", &self.address).field("ap", &self.ap).finish_non_exhaustive() } }

async fn stopped(rx: &mut watch::Receiver<bool>) { let _ = rx.wait_for(|s| *s).await; }
type Queued = (Data, OwnedSemaphorePermit);

/// Send what is queued. Once we stop: the rest of the queue, and then the end of the stream.
async fn write(mut tx: SendStream, mut out: mpsc::UnboundedReceiver<Queued>, mut stop: watch::Receiver<bool>) {
    loop {
        let next = tokio::select! { biased; m = out.recv() => m, _ = stopped(&mut stop) => { out.close(); out.recv().await } };
        let Some((m, _permit)) = next else { break };
        let kind = if matches!(m, Data::Text(_)) { TEXT } else { BINARY };
        if write_frame(&mut tx, kind, m.as_bytes()).await.is_err() { return }
    }
    let _ = tx.finish();
    let _ = tx.stopped().await;                      // all of it arrived
}
/// Take messages in. When the app is behind, stop reading: QUIC then makes the other side wait.
async fn read(mut rx: RecvStream, inbox: mpsc::UnboundedSender<Queued>, unread: Arc<Semaphore>, state: Arc<State>) -> FrameError {
    loop {
        let (kind, data) = match read_frame(&mut rx, MAX_MESSAGE).await { Ok(f) => f, Err(e) => return e };
        let Ok(permit) = unread.clone().acquire_many_owned(data.len() as u32).await else { return FrameError::Lost };
        state.touch();
        let m = if kind == BINARY { Data::Binary(data) } else { match String::from_utf8(data) { Ok(t) => Data::Text(t), Err(_) => return FrameError::Bad } };
        if inbox.send((m, permit)).is_err() { return FrameError::Lost }
    }
}
/// Answer mesh queries (SPEC §13), one at a time.
async fn control(peer: Peer, mut tx: SendStream, mut rx: RecvStream) -> FrameError {
    loop {
        let data = match read_frame(&mut rx, MAX_CONTROL).await { Ok((TEXT, d)) => d, Ok(_) => return FrameError::Bad, Err(e) => return e };
        let Some(q) = std::str::from_utf8(&data).ok().and_then(|s| s.strip_prefix('K')).and_then(unb64) else { continue };
        let p = peer.clone();
        let reply = tokio::task::spawn_blocking(move || p.mesh_reply(&q)).await.ok().flatten();      // it may use the network
        if let Some(r) = reply { if let Err(e) = write_frame(&mut tx, TEXT, format!("K{}", b64(&r)).as_bytes()).await { return e } }
    }
}

/// If the runtime goes away under us, whoever waits for the end still hears of it.
struct Ends(Arc<State>);
impl Drop for Ends {
    fn drop(&mut self) {
        self.0.stop.send_replace(true);
        self.0.ended.send_if_modified(|e| { let new = e.is_none(); if new { *e = Some(Closed::new(code::DONE, "shut down")) } new });
    }
}
/// From open to closed.
async fn run(peer: Peer, conn: iroh::endpoint::Connection, s: Streams, state: Arc<State>, out: mpsc::UnboundedReceiver<Queued>, inbox: mpsc::UnboundedSender<Queued>, limits: Limits) {
    let _ends = Ends(state.clone());
    let mut writer = tokio::spawn(write(s.app.0, out, state.stop.subscribe()));
    let mut reader = tokio::spawn(read(s.app.1, inbox, Arc::new(Semaphore::new(limits.waiting)), state.clone()));
    let mut control = tokio::spawn(control(peer, s.cx.0, s.cx.1));
    let mut stop = state.stop.subscribe();
    let mut tick = tokio::time::interval(TICK.min(limits.idle.unwrap_or(TICK)));
    let mut control_done = false;
    let first = loop {
        tokio::select! {
            e = &mut reader => break Some(e.unwrap_or(FrameError::Lost)),
            _ = stopped(&mut stop) => break None,
            e = &mut control, if !control_done => { control_done = true; if let Ok(FrameError::Bad) = e { break Some(FrameError::Bad) } }
            _ = tick.tick() => if limits.idle.is_some_and(|i| state.used.lock().unwrap().elapsed() > i) { state.ask(Closed::new(code::DONE, "idle")) },
        }
    };
    let asked = state.asked.lock().unwrap().clone();
    let how = match first {
        // we close: what was queued goes first, and the other side ends its stream when it has read ours
        None => {
            let _ = tokio::time::timeout(FLUSH, async { let _ = (&mut writer).await; let _ = (&mut reader).await; }).await;
            asked.unwrap_or_else(|| Closed::new(code::DONE, ""))
        }
        // we close too, and saw the other side's answer before our own request: it waits for our code
        Some(FrameError::End) if asked.is_some() => {
            let _ = tokio::time::timeout(FLUSH, &mut writer).await;
            asked.unwrap()
        }
        Some(FrameError::Bad) => Closed::new(code::PROTOCOL, "bad frame"),
        Some(FrameError::Lost) => match tokio::time::timeout(FLUSH, conn.closed()).await { Ok(e) => why(&e), Err(_) => Closed::new(code::DONE, "lost") },
        // they close: end our stream too, and wait for their code
        Some(FrameError::End) => {
            state.stop.send_replace(true);
            let _ = tokio::time::timeout(FLUSH, &mut writer).await;
            match tokio::time::timeout(FLUSH, conn.closed()).await { Ok(e) => why(&e), Err(_) => Closed::new(code::DONE, "") }
        }
    };
    close(&conn, &how);
    for t in [writer.abort_handle(), reader.abort_handle(), control.abort_handle()] { t.abort() }
    state.stop.send_replace(true);
    state.ended.send_replace(Some(how));
}
