//! For tests (feature `testing`): an anchor in memory, and the checks every transport must pass (SPEC §16).
use crate::bencode::{decode, dict, encode, Value};
use crate::conn::{code, Connection, Data, Path, RecvError, Transport};
use crate::crypto::{random, sha1, Identity};
use crate::net::Net;
use crate::peer::now_ms;
use crate::record::Beacon;
use crate::text::z32;
use crate::topic::Record;
use crate::{Event, Peer};
use std::collections::HashMap;
use std::io::{ErrorKind, Result};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// An anchor in this process: Beacons, inboxes, post boxes and topic records, reached without a network.
/// It trusts its callers and has no limits, so it is of no use outside tests.
#[derive(Clone)]
pub struct LocalAnchor(Arc<Store>);
struct Store { id: Identity, state: Mutex<State>, change: Condvar }
#[derive(Default)]
struct State { items: HashMap<Vec<u8>, (i64, Value)>, boxes: HashMap<Vec<u8>, Vec<(i64, Vec<u8>)>>, records: Vec<Record>, seq: i64 }

impl Default for LocalAnchor { fn default() -> Self { Self::new() } }
impl LocalAnchor {
    pub fn new() -> LocalAnchor { LocalAnchor(Arc::new(Store { id: Identity::generate(), state: Mutex::default(), change: Condvar::new() })) }
    pub fn line(&self) -> String { format!("corvax-anchor:{}@127.0.0.1:1", self.0.id.address()) }
    /// A peer that joined through this anchor, published its Beacon and listens.
    pub fn peer(&self) -> (Peer, mpsc::Receiver<Event>) { self.peer_with(Identity::generate(), vec![]) }
    pub fn peer_with(&self, id: Identity, fields: Vec<(String, String)>) -> (Peer, mpsc::Receiver<Event>) {
        let (p, events) = Peer::new(id, Arc::new(self.clone()));
        assert_eq!(p.join(&self.line()), 1);
        p.set_fields(fields);
        p.publish(None).expect("publish");
        p.listen();
        (p, events)
    }
    fn answer(&self, q: &str, a: &Value) -> Option<Value> {
        let bytes = |k: &str| a.get(k).and_then(Value::bytes).map(<[u8]>::to_vec);
        let mut s = self.0.state.lock().unwrap();
        Some(match q {
            "cx_hi" => dict([("k", Value::from(&self.0.id.ed_pub[..])), ("sig", Value::from(&self.0.id.sign(&[b"cx-hi".as_slice(), &bytes("n")?].concat())[..]))]),
            "put" => {
                let b = Beacon { key: bytes("k")?.try_into().ok()?, seq: a.get("seq")?.int()? as u64, sig: bytes("sig")?.try_into().ok()?, v: bytes("v")? };
                if !b.valid() { return None }
                let (at, seq) = (sha1(&b.key).to_vec(), b.seq as i64);
                if s.items.get(&at).map(|x| x.0 < seq).unwrap_or(true) { s.items.insert(at, (seq, a.clone())); }
                dict([])
            }
            "get" => s.items.get(&bytes("target")?).map(|x| x.1.clone()).unwrap_or(dict([])),
            "cx_send" | "cx_hold" => {
                s.seq += 1;
                let (n, to, msg) = (s.seq, bytes("to")?, bytes("msg")?);
                let b = s.boxes.entry(to).or_default();
                if !b.iter().any(|(_, m)| *m == msg) { b.push((n, msg)) }
                self.0.change.notify_all();
                dict([("queued", Value::Int(1))])
            }
            "cx_listen" => {
                let (k, after, until) = (bytes("k")?, a.get("after").and_then(Value::int).unwrap_or(0), Instant::now() + Duration::from_secs(5));
                loop {
                    let b = s.boxes.entry(k.clone()).or_default();
                    b.retain(|(n, _)| *n > after);
                    if !b.is_empty() || Instant::now() > until {
                        break dict([("msgs", Value::List(b.iter().map(|(n, m)| dict([("seq", Value::Int(*n)), ("msg", m.clone().into())])).collect()))])
                    }
                    s = self.0.change.wait_timeout(s, Duration::from_millis(200)).unwrap().0;
                }
            }
            "cx_tpub" => {
                let mut ok = vec![];
                for r in a.get("r")?.list()?.iter().filter_map(Record::read) {
                    let new = !s.records.iter().any(|x| x.t == r.t && x.k == r.k && x.seq >= r.seq);
                    if new { s.records.retain(|x| x.t != r.t || x.k != r.k); s.records.push(r) }
                    ok.push(Value::from(if new { "ok" } else { "stale" }));
                }
                dict([("ok", Value::List(ok)), ("now", Value::Int(now_ms() as i64))])
            }
            "cx_tfind" => {
                let t: Vec<&[u8]> = a.get("t")?.list()?.iter().filter_map(Value::bytes).collect();
                let r = s.records.iter().filter(|r| t.contains(&&r.t[..]) && r.exp > now_ms()).map(|r| r.encode().into()).collect();
                dict([("r", Value::List(r)), ("now", Value::Int(now_ms() as i64))])
            }
            _ => return None,
        })
    }
}
impl Net for LocalAnchor {
    fn post(&self, _url: &str, body: &[u8], _timeout: Duration) -> Result<Vec<u8>> {
        let bad = || std::io::Error::new(ErrorKind::InvalidData, "bad query");
        let m = decode(body).ok_or_else(bad)?;
        let r = self.answer(m.get("q").and_then(Value::str).ok_or_else(bad)?, m.get("a").ok_or_else(bad)?).ok_or_else(bad)?;
        Ok(encode(&dict([("t", m.get("t").cloned().ok_or_else(bad)?), ("y", "r".into()), ("r", r)])))
    }
}

const WAIT: Duration = Duration::from_secs(20);
type Pair = (Arc<dyn Connection>, Arc<dyn Connection>);

/// Open a connection from `a` to `b`, and return both ends.
pub fn open(a: &dyn Transport, b: &dyn Transport, b_address: &str, ap: Option<&str>) -> Pair {
    std::thread::scope(|s| {
        let dialled = s.spawn(|| a.connect(b_address, ap, WAIT).expect("connect"));
        let accepted = b.accept(WAIT).expect("accept").expect("a connection in time");
        (dialled.join().unwrap(), accepted)
    })
}
fn closed(c: &dyn Connection) -> crate::conn::Closed {
    match c.recv(WAIT) { Err(RecvError::Closed(x)) => x, other => panic!("expected the end, got {other:?}") }
}

/// What every transport must do (SPEC §16). `a` and `b` belong to different peers; `b` listens for the app protocols
/// "test" and none other. `codes`: this transport carries close codes and reasons.
pub fn check_transport(a: &dyn Transport, a_address: &str, b: &dyn Transport, b_address: &str, codes: bool) {
    // who, and how
    let (x, y) = open(a, b, b_address, Some("test"));
    assert_eq!((x.address(), y.address()), (b_address, a_address), "each side knows the other's address");
    assert_eq!((x.ap(), y.ap()), (Some("test"), Some("test")));
    assert_eq!((x.transport(), y.transport()), (a.name(), b.name()));
    assert_eq!((x.path(), y.path()), (Path::Direct, Path::Direct), "on one machine");
    assert_eq!(y.recv(Duration::from_millis(50)), Err(RecvError::Timeout), "nothing was sent yet");

    // text and binary, whole and in order, both ways; an empty one is refused
    for (from, to) in [(&x, &y), (&y, &x)] {
        let sent: Vec<Data> = (0..200).map(|i| if i % 3 == 0 { Data::Text(format!("æøå {i}")) } else { Data::Binary(vec![i as u8; 1 + i * 37]) }).collect();
        for m in &sent { from.send(m.clone()).unwrap() }
        for m in &sent { assert_eq!(&to.recv(WAIT).unwrap(), m) }
        assert_eq!(from.send("".into()).unwrap_err().kind(), ErrorKind::InvalidInput);
    }

    // the largest message arrives; a larger one is refused here, and the connection goes on
    for (from, to) in [(&x, &y), (&y, &x)] {
        let max = from.max_message();
        assert!((16_000..=crate::conn::MAX_MESSAGE).contains(&max), "{max}");
        let big = Data::Binary(random::<32>().into_iter().cycle().take(max).collect());
        from.send(big.clone()).unwrap();
        assert!(to.recv(WAIT).unwrap() == big, "{max} bytes arrive unchanged");
        assert_eq!(from.send(Data::Binary(vec![0; max + 1])).unwrap_err().kind(), ErrorKind::InvalidInput);
        from.send("still here".into()).unwrap();
        assert_eq!(to.recv(WAIT).unwrap(), "still here".into());
    }

    // much more than fits in any buffer, while the other side reads
    std::thread::scope(|s| {
        s.spawn(|| for i in 0..300u32 { x.send(Data::Binary([&i.to_be_bytes()[..], &[7; 30_000]].concat())).unwrap() });
        for i in 0..300u32 { assert_eq!(y.recv(WAIT).unwrap().as_bytes()[..4], i.to_be_bytes()) }
    });

    // closing: what was sent before arrives first, and then both sides know
    x.send("last".into()).unwrap();
    x.close(code::BUSY, "bye");
    assert!(x.send("too late".into()).is_err());
    assert_eq!(y.recv(WAIT).unwrap(), "last".into());
    let end = closed(&*y);
    if codes { assert_eq!((end.code, end.reason.as_str()), (code::BUSY, "bye")) }
    assert_eq!(closed(&*y), end, "and it stays closed");
    assert!(y.send("anyone?".into()).is_err());
    let mine = closed(&*x);
    assert_eq!((mine.code, mine.reason.as_str()), (code::BUSY, "bye"));

    // the side that accepted can close too, and a new connection can follow
    let (x, y) = open(a, b, b_address, None);
    assert_eq!((x.ap(), y.ap()), (None, None));
    y.close(code::DONE, "");
    assert_eq!(closed(&*x).code, code::DONE);

    // an app protocol the other side doesn't listen for never reaches its app
    assert!(a.connect(b_address, Some("other"), Duration::from_secs(3)).is_err());
    assert!(b.accept(Duration::from_millis(300)).unwrap().is_none());

    // a peer that nobody published
    assert!(a.connect(&z32(&random::<32>()), None, Duration::from_secs(3)).is_err());
}
