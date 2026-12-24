//! The bridge between a page (a WebSocket client that sends what a browser sends) and a peer, on this machine only.
use corvax::conn::{code, Connection};
use corvax::testing::LocalAnchor;
use corvax::{Identity, Peer};
use corvax_bridge::{Bridge, Options};
use corvax_iroh::{Config, Link, Network, Quic};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::time::{sleep, timeout};
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

const S: Duration = Duration::from_secs(1);
const SITE: &str = "https://example.org";
const ASK: &str = "0123456789abcdef";

struct Dir(PathBuf);
impl Dir { fn new() -> Dir { let d = std::env::temp_dir().join(format!("cx-bridge-{}", corvax::text::hex(&corvax::crypto::random::<8>()))); std::fs::create_dir_all(&d).unwrap(); Dir(d) } }
impl Drop for Dir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

async fn bridge(anchor: &LocalAnchor, dir: &Path) -> Bridge {
    Bridge::start(Options { seed: [1; 32], endpoint: [2; 32], dir: dir.into(), port: 0, anchors: anchor.line(), net: Arc::new(anchor.clone()), network: Network::Loopback, rest: S / 2 }).await.unwrap()
}
/// A peer that sends back what it gets.
async fn echo(anchor: &LocalAnchor, seed: u8, ap: &str) -> (Peer, Quic) {
    let (p, q) = silent(anchor, seed, ap).await;
    let me = q.clone();
    tokio::spawn(async move { while let Ok(l) = me.accept_async().await { tokio::spawn(async move { while let Ok(m) = l.recv_async().await { if l.send_async(m).await.is_err() { break } } }); } });
    (p, q)
}
async fn silent(anchor: &LocalAnchor, seed: u8, ap: &str) -> (Peer, Quic) {
    let a = anchor.clone();
    let p = tokio::task::spawn_blocking(move || a.peer_with(Identity::new([seed; 32]), vec![]).0).await.unwrap();
    let q = Quic::start(&p, corvax::crypto::random(), Config { network: Network::Loopback, listen: Some(vec![ap.into()]), ..Default::default() }).await.unwrap();
    let me = p.clone();
    tokio::task::spawn_blocking(move || me.publish(None).unwrap()).await.unwrap();
    (p, q)
}
async fn know(b: &Bridge, q: &Quic) { b.add_route(q.endpoint_id(), &q.local_addresses()).await }

struct Page(WebSocketStream<MaybeTlsStream<TcpStream>>);
impl Page {
    async fn open(b: &Bridge, origin: Option<&str>, host: Option<&str>, path: &str) -> Result<Page, u16> {
        let mut r = format!("ws://127.0.0.1:{}{path}", b.port()).into_client_request().unwrap();
        if let Some(o) = origin { r.headers_mut().insert("origin", o.parse().unwrap()); }
        if let Some(h) = host { r.headers_mut().insert("host", h.parse().unwrap()); }
        match tokio_tungstenite::connect_async(r).await {
            Ok((w, _)) => Ok(Page(w)),
            Err(tokio_tungstenite::tungstenite::Error::Http(r)) => Err(r.status().as_u16()),
            Err(e) => panic!("{e}"),
        }
    }
    async fn hello(b: &Bridge, origin: &str, to: &str, ap: &str, ask: &str, token: Option<&str>) -> Page {
        let mut p = Page::open(b, Some(origin), None, "/bridge").await.unwrap();
        p.say(json!({ "t": "hello", "v": 1, "to": to, "ap": ap, "ask": ask, "token": token })).await;
        p
    }
    async fn say(&mut self, v: Value) { self.0.send(Message::text(v.to_string())).await.unwrap() }
    async fn send(&mut self, id: u64, d: &str) { self.say(json!({ "t": "send", "id": id, "d": d })).await }
    async fn next(&mut self) -> Option<Message> {
        loop { match timeout(20 * S, self.0.next()).await.expect("the bridge says something") { Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}, Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return None, Some(Ok(m)) => return Some(m) } }
    }
    async fn get(&mut self) -> Value { serde_json::from_str(self.next().await.expect("not closed").to_text().unwrap()).unwrap() }
    /// The next message of this type.
    async fn until(&mut self, t: &str) -> Value {
        let mut before = Vec::new();
        loop {
            let Some(m) = self.next().await else { panic!("closed before {t}, after {before:?}") };
            let v: Value = serde_json::from_str(m.to_text().unwrap()).unwrap();
            if v["t"] == t { return v }
            before.push(v)
        }
    }
    async fn state(&mut self, s: &str) { loop { if self.until("state").await["state"] == s { return } } }
    async fn is(&mut self, t: &str) { assert_eq!(self.get().await["t"], t) }
    /// This is the answer, and then it is over.
    async fn ends(&mut self, t: &str) { self.is(t).await; assert!(self.next().await.is_none()) }
}
async fn asked(b: &Bridge) -> corvax_bridge::Question { for _ in 0..100 { if let Some(q) = b.question() { return q } sleep(S / 20).await } panic!("no question") }
/// Ask, and let the user say yes.
async fn allowed(b: &Bridge, origin: &str, to: &str, ap: &str) -> (Page, String) {
    let mut p = Page::hello(b, origin, to, ap, ASK, None).await;
    p.is("ask").await;
    let q = asked(b).await;
    assert_eq!((q.who.origin.as_str(), q.who.address.as_str(), q.who.ap.as_str()), (origin, to, ap));
    assert!(b.answer(&q.id, true));
    let t = p.get().await;
    assert_eq!(t["t"], "grant");
    (p, t["token"].as_str().unwrap().into())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_app_can_show_traffic_and_open_the_page() {
    let (anchor, dir) = (LocalAnchor::new(), Dir::new());
    let b = bridge(&anchor, &dir.0).await;
    let (p, q) = echo(&anchor, 9, "t/1").await;
    know(&b, &q).await;
    let (page, token) = allowed(&b, SITE, &p.address(), "t/1").await;
    let id = b.status()["grants"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(b.status()["grants"][0]["page"], Value::Null);
    drop(page);
    let hello = |at: &str| json!({ "t": "hello", "v": 1, "to": p.address(), "ap": "t/1", "ask": ASK, "token": token, "page": at });
    // a link to somewhere else is left out, also one that only looks like ours
    for (at, kept) in [("https://example.org/app/#x", true), ("https://example.org.evil.example/", false), ("https://evil.example/", false), ("javascript:alert(1)", false), ("https://example.org", false), ("https://example.org/a b", false)] {
        let mut page = Page::open(&b, Some(SITE), None, "/bridge").await.unwrap();
        page.say(hello(at)).await;
        page.state("connected").await;
        assert_eq!(b.status()["grants"][0]["page"], if kept { json!(at) } else { Value::Null }, "{at}");
        page.send(1, "hello").await;
        page.0.send(Message::binary(vec![0; 10])).await.unwrap();
        while !page.next().await.expect("not closed").is_binary() {}
        page.0.close(None).await.unwrap();
        while b.status()["grants"][0]["open"] == true { sleep(S / 50).await }
    }
    let sum = |i: usize| b.traffic()["hour"]["grants"][&id].as_array().unwrap().iter().map(|x| x[i].as_u64().unwrap()).sum::<u64>();
    assert_eq!(sum(1), 6 * 15);
    // a page that leaves at once may take the count of its last message with it
    assert!((6 * 5..=6 * 15).contains(&sum(2)));
    assert!(b.remove(&id));
    assert_eq!(b.traffic()["hour"]["grants"], json!({}));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_is_allowed_once_and_talks_to_its_peer() {
    let (anchor, dir) = (LocalAnchor::new(), Dir::new());
    let b = bridge(&anchor, &dir.0).await;
    let (p, q) = echo(&anchor, 9, "t/1").await;
    know(&b, &q).await;
    let (mut page, token) = allowed(&b, SITE, &p.address(), "t/1").await;
    page.state("connected").await;
    page.send(1, "hæ").await;
    assert_eq!(page.until("sent").await["id"], 1);
    assert_eq!(page.until("data").await["d"], "hæ");
    page.0.send(Message::binary(vec![0, 255])).await.unwrap();
    assert_eq!(page.next().await.unwrap(), Message::binary(vec![0, 255]));
    page.say(json!({ "t": "ping" })).await;
    page.is("pong").await;
    // the largest message there is, with characters that grow in JSON; then one too long, and an empty one
    let big = "\u{1}".repeat(1 << 20);
    page.send(2, &big).await;
    assert_eq!(page.until("data").await["d"], big.as_str());
    page.send(3, &"x".repeat((1 << 20) + 1)).await;
    assert_eq!(page.until("lost").await["id"], 3);
    page.send(4, "").await;
    assert_eq!(page.until("lost").await["id"], 4);
    let s = b.status();
    assert_eq!((&s["grants"][0]["open"], &s["grants"][0]["path"]), (&json!(true), &json!("direct")));
    drop(page);

    // next time without a question, also after a restart
    let mut page = Page::hello(&b, SITE, &p.address(), "t/1", ASK, Some(&token)).await;
    page.is("state").await;
    page.state("connected").await;
    drop(page);
    let b2 = bridge(&anchor, &dir.0).await;
    know(&b2, &q).await;
    let mut page = Page::hello(&b2, SITE, &p.address(), "t/1", ASK, Some(&token)).await;
    page.state("connected").await;
    page.send(1, "again").await;
    assert_eq!(page.until("data").await["d"], "again");
    // the token is nowhere on the disk
    for f in ["grants.json", "log.txt"] { assert!(!std::fs::read_to_string(dir.0.join(f)).unwrap().contains(&token)) }
}

#[tokio::test(flavor = "multi_thread")]
async fn strangers_are_refused() {
    let (anchor, dir) = (LocalAnchor::new(), Dir::new());
    let b = bridge(&anchor, &dir.0).await;
    let host = |h: &str| format!("{h}:{}", b.port());
    for (origin, h, path) in [
        (None, None, "/bridge"), (Some("null"), None, "/bridge"), (Some("http://example.org"), None, "/bridge"), (Some("https://"), None, "/bridge"), (Some("https://a b"), None, "/bridge"),
        (Some(SITE), Some(host("evil.example")), "/bridge"), (Some(SITE), Some("127.0.0.1".into()), "/bridge"), (Some(SITE), None, "/"), (Some(SITE), None, "/krpc"),
    ] { assert_eq!(Page::open(&b, origin, h.as_deref(), path).await.err(), Some(403), "{origin:?} {h:?} {path}") }
    assert!(Page::open(&b, Some(SITE), Some(&host("localhost")), "/bridge").await.is_ok());

    let peer = Identity::new([9; 32]).address();
    for h in [json!({ "t": "hello", "v": 2, "to": peer, "ap": "t/1", "ask": ASK }), json!({ "t": "hello", "v": 1, "to": "nobody", "ap": "t/1", "ask": ASK }),
        json!({ "t": "hello", "v": 1, "to": peer, "ap": "", "ask": ASK }), json!({ "t": "hello", "v": 1, "to": peer, "ap": "t/1", "ask": "short" }),
        json!({ "t": "hello", "v": 1, "to": peer, "ap": "t/1", "ask": ASK, "token": 5 }), json!({ "t": "send", "id": 1, "d": "x" }), json!([])] {
        let mut p = Page::open(&b, Some(SITE), None, "/bridge").await.unwrap();
        p.say(h).await;
        let v = p.get().await;
        assert_eq!((&v["t"], &v["v"]), (&json!("bad"), &json!(1)));
        assert!(p.next().await.is_none());
    }
    assert!(b.question().is_none(), "none of it reached the user");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_opens_only_what_was_allowed() {
    let (anchor, dir) = (LocalAnchor::new(), Dir::new());
    let b = bridge(&anchor, &dir.0).await;
    let (p, q) = echo(&anchor, 9, "t/1").await;
    know(&b, &q).await;
    let (page, token) = allowed(&b, SITE, &p.address(), "t/1").await;
    drop(page);
    let other = Identity::new([8; 32]).address();
    for (origin, to, ap, t) in [("https://evil.example", p.address(), "t/1", token.as_str()), (SITE, other, "t/1", &token), (SITE, p.address(), "t/2", &token), (SITE, p.address(), "t/1", "wrong"), (SITE, p.address(), "t/1", "")] {
        Page::hello(&b, origin, &to, ap, ASK, Some(t)).await.ends("removed").await;
    }
    // a program that fakes the website's name has no token: the user is asked, and nothing else happens
    let mut fake = Page::hello(&b, SITE, &p.address(), "t/1", "another-0123456789", None).await;
    fake.is("ask").await;
    b.answer(&asked(&b).await.id, false);
    fake.ends("refused").await;
    // the real one still works
    Page::hello(&b, SITE, &p.address(), "t/1", ASK, Some(&token)).await.state("connected").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_question_at_a_time_and_no_nagging() {
    let (anchor, dir) = (LocalAnchor::new(), Dir::new());
    let b = bridge(&anchor, &dir.0).await;
    let peer = Identity::new([9; 32]).address();
    let mut p = Page::hello(&b, SITE, &peer, "t/1", ASK, None).await;
    p.is("ask").await;
    Page::hello(&b, "https://other.example", &peer, "t/1", ASK, None).await.ends("busy").await;
    // the page leaves while the user is in the app, and the answer waits for it: for the same page only, and once
    drop(p);
    sleep(S / 5).await;
    assert!(b.answer(&asked(&b).await.id, true));
    let mut fake = Page::hello(&b, SITE, &peer, "t/1", "another-0123456789", None).await;
    fake.is("ask").await;
    let mut p = Page::hello(&b, SITE, &peer, "t/1", ASK, None).await;
    p.is("grant").await;
    let q = asked(&b).await;
    assert!(b.answer(&q.id, false));
    assert!(!b.answer(&q.id, true), "a question is answered once");
    fake.ends("refused").await;
    // refused means quiet for a while, for the whole website
    Page::hello(&b, SITE, &Identity::new([8; 32]).address(), "t/9", ASK, None).await.ends("refused").await;
    assert!(b.question().is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_grant_ends_its_connection() {
    let (anchor, dir) = (LocalAnchor::new(), Dir::new());
    let b = bridge(&anchor, &dir.0).await;
    let (p, q) = silent(&anchor, 9, "t/1").await;
    let (p2, q2) = echo(&anchor, 8, "t/1").await;
    know(&b, &q).await;
    know(&b, &q2).await;
    let (mut one, token) = allowed(&b, SITE, &p.address(), "t/1").await;
    let link: Arc<Link> = timeout(20 * S, q.accept_async()).await.unwrap().unwrap();
    assert_eq!(link.address(), b.address(), "the peer sees the bridge's own address");
    one.state("connected").await;
    // another website, with its own peer, at the same time
    let (mut two, _) = allowed(&b, "https://other.example", &p2.address(), "t/1").await;
    two.state("connected").await;
    let id = b.status()["grants"][0]["id"].as_str().unwrap().to_string();
    assert!(b.remove(&id));
    assert!(!b.remove(&id));
    one.ends("removed").await;
    assert_eq!(timeout(20 * S, link.closed_async()).await.unwrap().code, code::DONE);
    Page::hello(&b, SITE, &p.address(), "t/1", ASK, Some(&token)).await.ends("removed").await;
    two.send(1, "still here").await;
    assert_eq!(two.until("data").await["d"], "still here");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_newer_page_takes_over() {
    let (anchor, dir) = (LocalAnchor::new(), Dir::new());
    let b = bridge(&anchor, &dir.0).await;
    let (p, q) = echo(&anchor, 9, "t/1").await;
    know(&b, &q).await;
    let (mut old, token) = allowed(&b, SITE, &p.address(), "t/1").await;
    old.state("connected").await;
    let mut new = Page::hello(&b, SITE, &p.address(), "t/1", ASK, Some(&token)).await;
    old.ends("replaced").await;
    new.state("connected").await;
    new.send(1, "new").await;
    assert_eq!(new.until("data").await["d"], "new");
    assert_eq!(b.status()["grants"][0]["open"], true);
}

#[tokio::test(flavor = "multi_thread")]
async fn it_comes_back_by_itself() {
    let (anchor, dir) = (LocalAnchor::new(), Dir::new());
    let b = bridge(&anchor, &dir.0).await;
    let peer = Identity::new([9; 32]).address();
    // nobody there yet
    let (mut page, _) = allowed(&b, SITE, &peer, "t/1").await;
    page.state("offline").await;
    page.send(1, "too early").await;
    assert_eq!(page.until("lost").await["id"], 1);
    let (_p, q) = echo(&anchor, 9, "t/1").await;
    know(&b, &q).await;
    page.state("connected").await;
    // the peer restarts, with another endpoint
    q.shutdown().await;
    page.state("connecting").await;
    let (_p, q) = echo(&anchor, 9, "t/1").await;
    know(&b, &q).await;
    page.state("connected").await;
    page.send(2, "back").await;
    assert_eq!(page.until("data").await["d"], "back");
    // a change of network that harms nothing leaves the connection alone
    b.network_changed("Wi-Fi").await;
    page.send(3, "still").await;
    assert_eq!(page.until("sent").await["id"], 3);
    assert_eq!(page.until("data").await["d"], "still");
}

/// An idle phone must not spend its owner's mobile data.
#[tokio::test(flavor = "multi_thread")]
async fn it_leaves_the_network_when_no_page_needs_it() {
    let (anchor, dir) = (LocalAnchor::new(), Dir::new());
    let b = bridge(&anchor, &dir.0).await;
    let (p, q) = echo(&anchor, 9, "t/1").await;
    know(&b, &q).await;
    assert!(!b.is_online().await);
    let (mut page, token) = allowed(&b, SITE, &p.address(), "t/1").await;
    page.state("connected").await;
    sleep(S).await;                     // longer than it rests: a page that says nothing still needs it
    assert!(b.is_online().await);
    drop(page);
    // a page that comes back at once keeps it, and one that comes later opens it again
    let mut page = Page::hello(&b, SITE, &p.address(), "t/1", ASK, Some(&token)).await;
    page.state("connected").await;
    drop(page);
    timeout(5 * S, async { while b.is_online().await { sleep(S / 20).await } }).await.expect("offline when nobody needs it");
    b.network_changed("Wi-Fi").await;
    assert!(!b.is_online().await);
    let mut page = Page::hello(&b, SITE, &p.address(), "t/1", ASK, Some(&token)).await;
    page.state("connected").await;
    page.send(1, "again").await;
    assert_eq!(page.until("data").await["d"], "again");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_says_no() {
    let (anchor, dir) = (LocalAnchor::new(), Dir::new());
    let b = bridge(&anchor, &dir.0).await;
    let (p, q) = echo(&anchor, 9, "something-else").await;
    know(&b, &q).await;
    allowed(&b, SITE, &p.address(), "t/1").await.0.state("refused").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn too_many_pages() {
    let (anchor, dir) = (LocalAnchor::new(), Dir::new());
    let b = bridge(&anchor, &dir.0).await;
    let mut pages = vec![];
    for _ in 0..4 { let mut p = Page::open(&b, Some(SITE), None, "/bridge").await.unwrap(); p.0.flush().await.unwrap(); pages.push(p) }
    sleep(S / 5).await;
    Page::open(&b, Some(SITE), None, "/bridge").await.unwrap().ends("busy").await;
    assert!(Page::open(&b, Some("https://other.example"), None, "/bridge").await.is_ok());
    pages.pop();
    sleep(S / 5).await;
    let mut p = Page::open(&b, Some(SITE), None, "/bridge").await.unwrap();
    p.say(json!({ "t": "nothing" })).await;
    p.is("bad").await;
}


#[tokio::test(flavor = "multi_thread")]
async fn a_page_hears_that_its_peer_refused_after_the_hello() {
    let (anchor, dir) = (LocalAnchor::new(), Dir::new());
    let b = bridge(&anchor, &dir.0).await;
    let (p, q) = silent(&anchor, 9, "t/1").await;
    know(&b, &q).await;
    let (mut page, _) = allowed(&b, SITE, &p.address(), "t/1").await;
    let link = q.accept_async().await.unwrap();
    page.state("connected").await;
    page.send(1, "let me in").await;
    assert!(link.recv_async().await.is_ok());
    link.close(corvax::conn::code::REFUSED, "not you");
    // and not "connecting": it tries again only after a while
    assert_eq!(page.until("state").await["state"], "refused");
}
