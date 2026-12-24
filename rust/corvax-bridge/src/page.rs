//! One page: who it is, whether the user allows it, and then messages both ways until it leaves.
use crate::grants::{Asked, Who, ANSWER_WITHIN};
use crate::{Bridge, Open};
use corvax::conn::{check, code, Connection, Data, Path, MAX_MESSAGE};
use corvax::text::key32;
use corvax_iroh::Link;
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::io::ErrorKind;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::sync::Notify;
use tokio::time::{sleep, timeout, Instant};
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::{http::StatusCode, protocol::WebSocketConfig, Message};
use tokio_tungstenite::{accept_hdr_async_with_config, WebSocketStream};

const VERSION: u64 = 1;
const HELLO: Duration = Duration::from_secs(10);
const STUCK: Duration = Duration::from_secs(10);
const DIAL: Duration = Duration::from_secs(20);
const FIRST_PAUSE: Duration = Duration::from_secs(1);
const LONGEST_PAUSE: Duration = Duration::from_secs(30);
/// After a change of network, a connection on which nothing arrives for this long is opened again.
const SILENT: Duration = Duration::from_secs(3);
const PAGES: usize = 16;
const PAGES_PER_ORIGIN: usize = 4;
const MAX_FRAME: usize = 6 * MAX_MESSAGE + 1024;

struct Out(SplitSink<WebSocketStream<TcpStream>, Message>);
impl Out {
    /// False: the page is gone, or takes nothing.
    async fn frame(&mut self, m: Message) -> bool { matches!(timeout(STUCK, self.0.send(m)).await, Ok(Ok(()))) }
    async fn say(&mut self, v: Value) -> bool { self.frame(Message::text(v.to_string())).await }
    async fn last(mut self, v: Value) { if self.say(v).await { let _ = timeout(STUCK, self.0.close()).await; } }
}
/// A message on its way to the peer.
type Sending<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = std::io::Result<()>> + Send + 'a>>;
type In = SplitStream<WebSocketStream<TcpStream>>;

/// Counted while it lives.
struct Place { bridge: Bridge, origin: String }
impl Place {
    fn take(bridge: &Bridge, origin: &str) -> Option<Place> {
        let mut p = bridge.0.pages.lock().unwrap();
        if p.values().sum::<usize>() >= PAGES || p.get(origin).is_some_and(|n| *n >= PAGES_PER_ORIGIN) { return None }
        *p.entry(origin.into()).or_default() += 1;
        Some(Place { bridge: bridge.clone(), origin: origin.into() })
    }
}
impl Drop for Place {
    fn drop(&mut self) {
        let mut p = self.bridge.0.pages.lock().unwrap();
        if let Some(n) = p.get_mut(&self.origin) { *n -= 1; if *n == 0 { p.remove(&self.origin); } }
    }
}

/// The page that talks to this peer now. A newer one, by when it said hello, replaces it.
struct Turn { bridge: Bridge, grant: String, key: (String, String), end: Arc<Notify>, busy: Arc<tokio::sync::Mutex<()>> }
impl Turn {
    fn take(bridge: &Bridge, who: &Who, grant: &str, page: Option<String>, hello: u64) -> Option<Turn> {
        let (key, end) = ((who.address.clone(), who.ap.clone()), Arc::new(Notify::new()));
        let busy = {
            let mut open = bridge.0.open.lock().unwrap();
            // this page was slow, and may be gone already
            if open.get(&key).is_some_and(|o| o.hello > hello) { return None }
            bridge.0.grants.lock().unwrap().opens(grant, page);
            let busy = open.get(&key).map(|o| o.busy.clone()).unwrap_or_default();
            if let Some(o) = open.insert(key.clone(), Open { grant: grant.into(), path: None, hello, end: end.clone(), busy: busy.clone() }) { o.end.notify_one() }
            busy
        };
        bridge.touch();
        Some(Turn { bridge: bridge.clone(), grant: grant.into(), key, end, busy })
    }
    fn count(&self, received: usize, sent: usize) { self.bridge.count(&self.grant, received, sent) }
    fn path(&self, path: Option<&'static str>) {
        if let Some(o) = self.bridge.0.open.lock().unwrap().get_mut(&self.key) { if Arc::ptr_eq(&o.end, &self.end) { o.path = path } }
        self.bridge.touch();
    }
}
impl Drop for Turn {
    fn drop(&mut self) {
        {
            let mut open = self.bridge.0.open.lock().unwrap();
            if open.get(&self.key).is_some_and(|o| Arc::ptr_eq(&o.end, &self.end)) { open.remove(&self.key); }
        }
        self.bridge.touch();
    }
}

fn origin_of(q: &Request, port: u16) -> Option<String> {
    let one = |k: &str| { let mut v = q.headers().get_all(k).iter(); match (v.next(), v.next()) { (Some(v), None) => v.to_str().ok(), _ => None } };
    let host = one("host")?;
    if q.uri().path() != "/bridge" || (host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}")) { return None }
    let o = one("origin")?;
    let name = o.strip_prefix("https://")?;
    let ok = !name.is_empty() && o.len() <= 255 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.:[]_".contains(&b));
    ok.then(|| o.to_ascii_lowercase())
}

pub async fn serve(bridge: Bridge, s: TcpStream) {
    let _ = s.set_nodelay(true);
    let mut origin = None;
    #[allow(clippy::result_large_err)]              // tungstenite's own type
    let look = |q: &Request, r: Response| {
        origin = origin_of(q, bridge.0.port);
        if origin.is_some() { return Ok(r) }
        let mut no = ErrorResponse::new(None);
        *no.status_mut() = StatusCode::FORBIDDEN;
        Err(no)
    };
    let limits = WebSocketConfig::default().max_message_size(Some(MAX_FRAME)).max_frame_size(Some(MAX_FRAME));
    let Ok(Ok(ws)) = timeout(HELLO, accept_hdr_async_with_config(s, look, Some(limits))).await else { return };
    let Some(origin) = origin else { return };
    let (tx, mut rx) = ws.split();
    let mut out = Out(tx);
    let Some(_place) = Place::take(&bridge, &origin) else { return out.last(json!({ "t": "busy" })).await };
    let Ok(Some(Ok(Message::Text(hello)))) = timeout(HELLO, rx.next()).await else { return };
    let Some(Hello { who, ask, token, page }) = read_hello(&hello, origin) else { return out.last(json!({ "t": "bad", "v": VERSION })).await };

    let order = bridge.0.hellos.fetch_add(1, Ordering::Relaxed);
    let grant = match token {
        Some(t) => {
            let known = bridge.0.grants.lock().unwrap().check(&who, &t);
            match known { Some(g) => g, None => return out.last(json!({ "t": "removed" })).await }
        }
        None => match question(&bridge, &who, &ask, &mut out, &mut rx).await { Some(g) => g, None => return },
    };
    let Some(turn) = Turn::take(&bridge, &who, &grant, page, order) else { return out.last(json!({ "t": "replaced" })).await };
    // removed while we were getting here
    if !bridge.0.grants.lock().unwrap().has(&grant) { return out.last(json!({ "t": "removed" })).await }
    tokio::select! {
        _ = turn.end.notified() => {}
        _ = async {
            // the page before us closes its connection first, or we would get that one
            let _ours = turn.busy.lock().await;
            talk(&bridge, &who, &turn, &mut out, &mut rx).await
        } => return,
    }
    let kept = bridge.0.grants.lock().unwrap().has(&grant);
    out.last(json!({ "t": if kept { "replaced" } else { "removed" } })).await
}

struct Hello { who: Who, ask: String, token: Option<String>, page: Option<String> }
fn read_hello(text: &str, origin: String) -> Option<Hello> {
    let h: Value = serde_json::from_str(text).ok()?;
    let s = |k: &str| h[k].as_str().map(String::from);
    if h["t"] != "hello" || h["v"].as_u64()? != VERSION { return None }
    let (address, ap, ask) = (s("to")?, s("ap")?, s("ask")?);
    key32(&address)?;
    let printable = |s: &str| s.bytes().all(|b| (0x21..0x7f).contains(&b));
    if !(1..=64).contains(&ap.len()) || !printable(&ap) || !(16..=64).contains(&ask.len()) || !printable(&ask) { return None }
    let token = match &h["token"] { Value::Null => None, Value::String(t) => Some(t.clone()), _ => return None };
    // only on its own origin: a page can't put a link to somewhere else in the app's list
    let page = s("page").filter(|p| p.len() <= 1024 && printable(p) && p.strip_prefix(origin.as_str()).is_some_and(|r| r.starts_with('/')));
    Some(Hello { who: Who { origin, address, ap }, ask, token, page })
}

/// Let the user decide. Returns the new grant, once the page has its token.
async fn question(bridge: &Bridge, who: &Who, ask: &str, out: &mut Out, rx: &mut In) -> Option<String> {
    let until = Instant::now() + ANSWER_WITHIN + Duration::from_secs(1);
    let mut told = false;
    let mut changed = bridge.0.changed.subscribe();
    loop {
        changed.borrow_and_update();
        let asked = bridge.0.grants.lock().unwrap().ask(who, ask);
        match asked {
            Asked::Granted { id, token } => {
                bridge.note(&format!("{} is connected", who.origin));
                bridge.touch();
                return out.say(json!({ "t": "grant", "token": token })).await.then_some(id);
            }
            no @ (Asked::Refused | Asked::Busy) => {
                if out.say(json!({ "t": if no == Asked::Busy { "busy" } else { "refused" } })).await { let _ = timeout(STUCK, out.0.close()).await; }
                return None;
            }
            Asked::Waiting => if !told {
                told = true;
                bridge.note(&format!("{} asks for a connection", who.origin));
                bridge.touch();
                changed.borrow_and_update();
                if !out.say(json!({ "t": "ask" })).await { return None }
            },
        }
        tokio::select! {
            _ = changed.changed() => {}
            _ = tokio::time::sleep_until(until) => {}
            m = rx.next() => match m {
                Some(Ok(Message::Text(t))) => if is_ping(&t) && !out.say(json!({ "t": "pong" })).await { return None },
                Some(Ok(Message::Close(_)) | Err(_)) | None => return None,         // the question stays: the page may come back
                _ => {}
            },
        }
    }
}
fn is_ping(t: &str) -> bool { t.len() < 100 && serde_json::from_str::<Value>(t).is_ok_and(|v| v["t"] == "ping") }

fn state(name: &str, path: Option<&str>) -> Value { match path { Some(p) => json!({ "t": "state", "state": name, "path": p }), None => json!({ "t": "state", "state": name }) } }
fn path(l: &Link) -> &'static str { match l.path() { Path::Relayed => "relayed", _ => "direct" } }

/// Closed when dropped, so that the next dial doesn't get this one again.
struct Held(Arc<Link>);
impl Drop for Held { fn drop(&mut self) { self.0.close(corvax::conn::code::DONE, "") } }

/// Keep the page connected to its peer until the page leaves.
async fn talk(bridge: &Bridge, who: &Who, turn: &Turn, out: &mut Out, rx: &mut In) {
    let mut pause = FIRST_PAUSE;
    let mut network = bridge.0.network.subscribe();
    let mut first = true;
    let _needs = bridge.needs();
    if !out.say(state("connecting", None)).await { return }
    loop {
        network.borrow_and_update();
        let t = Instant::now();
        let dial = async { bridge.join().await?; bridge.quic().await?.connect_async(&who.address, Some(&who.ap), DIAL).await };
        tokio::pin!(dial);
        // the page may talk while we dial, but nothing can be sent
        let got = loop { tokio::select! {
            r = &mut dial => break r,
            m = rx.next() => if !unsent(m, out).await { return },
        } };
        let wait = match got {
            Ok(l) => {
                let link = Held(l);
                bridge.note(&format!("connected in {} ms, {}", t.elapsed().as_millis(), path(&link.0)));
                let since = Instant::now();
                let Some(why) = connected(&link.0, turn, &mut network, out, rx).await else { return };
                turn.path(None);
                let refused = why == code::REFUSED;
                bridge.note(if refused { "the peer refused" } else { "lost the connection" });
                if !out.say(state(if refused { "refused" } else { "connecting" }, None)).await { return }
                // straight away, unless it never lasts
                if !refused && since.elapsed() > LONGEST_PAUSE { pause = FIRST_PAUSE; continue }
                if refused { LONGEST_PAUSE } else { pause }
            }
            Err(e) => {
                let refused = e.kind() == ErrorKind::ConnectionRefused;
                if first { bridge.note(&format!("couldn't connect: {e}")) }
                first = false;
                if !out.say(state(if refused { "refused" } else { "offline" }, None)).await { return }
                if refused { LONGEST_PAUSE } else { pause }
            }
        };
        pause = (pause * 2).min(LONGEST_PAUSE);
        let rest = sleep(wait);
        tokio::pin!(rest);
        loop { tokio::select! {
            _ = &mut rest => break,
            _ = network.changed() => { pause = FIRST_PAUSE; break }
            m = rx.next() => if !unsent(m, out).await { return },
        } }
    }
}
/// What the page says while there is no connection. False: it left.
async fn unsent(m: Option<Result<Message, tokio_tungstenite::tungstenite::Error>>, out: &mut Out) -> bool {
    match m {
        Some(Ok(Message::Text(t))) => match serde_json::from_str::<Value>(&t) {
            Ok(v) if v["t"] == "ping" => out.say(json!({ "t": "pong" })).await,
            Ok(v) if v["t"] == "send" => out.say(json!({ "t": "lost", "id": v["id"], "why": "no connection" })).await,
            _ => true,
        },
        Some(Ok(Message::Close(_)) | Err(_)) | None => false,
        _ => true,
    }
}

/// Messages both ways, until the page leaves (`None`) or the connection to the peer ends, with its close code.
async fn connected(link: &Arc<Link>, turn: &Turn, network: &mut tokio::sync::watch::Receiver<u64>, out: &mut Out, rx: &mut In) -> Option<u32> {
    let mut shown = path(link);
    turn.path(Some(shown));
    if !out.say(state("connected", Some(shown))).await { return None }
    let mut look = tokio::time::interval(Duration::from_secs(2));
    let mut doubt: Option<(Instant, u64)> = None;
    // one message at a time from the page: a full connection makes the page wait, while messages to it still flow
    let mut going: Option<(Value, bool, usize, Sending)> = None;
    loop {
        tokio::select! {
            m = link.recv_async() => {
                match &m { Ok(Data::Text(d)) => turn.count(d.len(), 0), Ok(Data::Binary(b)) => turn.count(b.len(), 0), Err(_) => {} }
                let ok = match m { Ok(Data::Text(d)) => out.say(json!({ "t": "data", "d": d })).await, Ok(Data::Binary(b)) => out.frame(Message::binary(b)).await, Err(e) => return Some(e.code) };
                if !ok { return None }
            }
            r = async { going.as_mut().unwrap().3.as_mut().await }, if going.is_some() => {
                let (id, told, size, _) = going.take().unwrap();
                if r.is_ok() { turn.count(0, size) }
                let answer = match r { Ok(()) => json!({ "t": "sent", "id": id }), Err(_) => json!({ "t": "lost", "id": id, "why": "no connection" }) };
                if told && !out.say(answer).await { return None }
            }
            m = rx.next(), if going.is_none() => match m {
                Some(Ok(Message::Text(t))) => {
                    let Ok(mut v) = serde_json::from_str::<Value>(&t) else { continue };
                    if v["t"] == "ping" { if !out.say(json!({ "t": "pong" })).await { return None } continue }
                    if v["t"] != "send" { continue }
                    let (id, Value::String(d)) = (v["id"].take(), v["d"].take()) else { continue };
                    let (size, d) = (d.len(), Data::Text(d));
                    if check(&d, MAX_MESSAGE).is_err() { if !out.say(json!({ "t": "lost", "id": id, "why": "empty or too long" })).await { return None } continue }
                    going = Some((id, true, size, Box::pin(link.send_async(d))));
                }
                Some(Ok(Message::Binary(b))) => {
                    let (size, d) = (b.len(), Data::Binary(b.to_vec()));
                    if check(&d, MAX_MESSAGE).is_ok() { going = Some((Value::Null, false, size, Box::pin(link.send_async(d)))) }
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => return None,
                _ => {}
            },
            _ = network.changed() => doubt = Some((Instant::now(), link.received())),
            _ = async { sleep(Duration::from_millis(250)).await }, if doubt.is_some() => {
                let (since, bytes) = doubt.unwrap();
                if link.received() > bytes { doubt = None } else if since.elapsed() > SILENT { return Some(code::DONE) }
            }
            _ = look.tick() => {
                turn.count(0, 0);
                let now = path(link);
                if now != shown { shown = now; turn.path(Some(shown)); if !out.say(state("connected", Some(shown))).await { return None } }
            }
        }
    }
}
