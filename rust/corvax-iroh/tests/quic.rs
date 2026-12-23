//! QUIC through the checks every transport must pass, on this machine: no relay, no lookup, an anchor in memory.
use corvax::conn::{code, Data, RecvError, Transport};
use corvax::testing::{check_transport, open, LocalAnchor};
use corvax::Peer;
use corvax_iroh::{Config, Network, Quic};
use std::io::ErrorKind;
use std::time::Duration;

const S: Duration = Duration::from_secs(1);
fn config() -> Config { Config { network: Network::Loopback, listen: Some(vec!["test".into()]), ..Default::default() } }
fn key() -> [u8; 32] { corvax::crypto::random() }
fn node(anchor: &LocalAnchor, config: Config) -> (Peer, Quic) {
    let (p, _) = anchor.peer();
    let q = Quic::bind(&p, key(), config).unwrap();
    p.publish(None).unwrap();
    (p, q)
}
fn know(a: &Quic, b: &Quic) { a.add_route(b.endpoint_id(), &b.local_addresses()); b.add_route(a.endpoint_id(), &a.local_addresses()); }
fn pair(ca: Config, cb: Config) -> ((Peer, Quic), (Peer, Quic)) {
    let anchor = LocalAnchor::new();
    let (a, b) = (node(&anchor, ca), node(&anchor, cb));
    know(&a.1, &b.1);
    (a, b)
}

#[test]
fn quic_is_a_transport() {
    let ((pa, a), (pb, b)) = pair(config(), config());
    check_transport(&a, &pa.address(), &b, &pb.address(), true);
}

#[test]
fn an_open_connection_is_used_again() {
    let ((_, a), (pb, b)) = pair(config(), config());
    let (x, y) = open(&a, &b, &pb.address(), Some("test"));
    assert!(x.rtt().is_some());
    let again = a.connect(&pb.address(), Some("test"), 10 * S).unwrap();
    again.send("same".into()).unwrap();
    assert_eq!(y.recv(10 * S).unwrap(), "same".into());
    assert!(b.accept(S / 2).unwrap().is_none(), "no second connection");
    // another app protocol gets its own
    let other = a.connect(&pb.address(), None, 10 * S).unwrap();
    let y2 = b.accept(10 * S).unwrap().unwrap();
    other.send("other".into()).unwrap();
    assert_eq!(y2.recv(10 * S).unwrap(), "other".into());
    // the last handle gone: closed
    drop(x);
    again.send("one left".into()).unwrap();
    assert_eq!(y.recv(10 * S).unwrap(), "one left".into());
    drop(again);
    assert!(matches!(y.recv(10 * S), Err(RecvError::Closed(_))));
}

#[test]
fn both_dial_at_once_and_get_one_connection() {
    for _ in 0..12 {
        let ((pa, a), (pb, b)) = pair(config(), config());
        let (x, y) = std::thread::scope(|s| {
            let x = s.spawn(|| a.connect(&pb.address(), Some("test"), 10 * S).unwrap());
            let y = s.spawn(|| b.connect(&pa.address(), Some("test"), 10 * S).unwrap());
            (x.join().unwrap(), y.join().unwrap())
        });
        // one side may finish before the other one has dialled: then the connection came through accept
        let (qa, qb) = (a.accept(S / 5).unwrap(), b.accept(S / 5).unwrap());
        assert!(!(qa.is_some() && qb.is_some()));
        x.send("from a".into()).unwrap();
        y.send("from b".into()).unwrap();
        assert_eq!(y.recv(10 * S).unwrap(), "from a".into());
        assert_eq!(x.recv(10 * S).unwrap(), "from b".into());
    }
}

#[test]
fn a_restarted_peer_replaces_its_old_connection() {
    let anchor = LocalAnchor::new();
    let ((pa, a), (pb, b)) = (node(&anchor, config()), node(&anchor, config()));
    know(&a, &b);
    let (_x, y) = open(&a, &b, &pb.address(), Some("test"));
    // the same peer with a new endpoint key, while b still thinks the old connection is open
    let a2 = Quic::bind(&pa, key(), config()).unwrap();
    pa.publish(None).unwrap();
    know(&a2, &b);
    let (x2, y2) = open(&a2, &b, &pb.address(), Some("test"));
    let Err(RecvError::Closed(c)) = y.recv(10 * S) else { panic!() };
    assert_eq!(c.code, code::DUPLICATE);
    x2.send("new".into()).unwrap();
    assert_eq!(y2.recv(10 * S).unwrap(), "new".into());
    // and b finds the new endpoint, though it may have read the old Beacon before
    y2.close(code::DONE, "");
    assert!(matches!(x2.recv(10 * S), Err(RecvError::Closed(_))));
    b.connect(&pa.address(), Some("test"), 20 * S).unwrap();
}

#[test]
fn limits() {
    let one = Config { max_connections: 1, idle: Some(S), ..config() };
    let ((_, a), (pb, b)) = pair(config(), one);
    let (x, y) = open(&a, &b, &pb.address(), Some("test"));
    assert_eq!(a.connect(&pb.address(), None, 10 * S).err().unwrap().kind(), ErrorKind::ResourceBusy);
    // b doesn't read: the sender waits instead of filling b's memory
    let n = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        s.spawn(|| for _ in 0..40 { x.send(Data::Binary(vec![1; 1 << 20])).unwrap(); n.fetch_add(1, std::sync::atomic::Ordering::Relaxed); });
        std::thread::sleep(S / 2);
        let sent = n.load(std::sync::atomic::Ordering::Relaxed);
        assert!(sent < 20, "{sent} MiB went out unread");
        for _ in 0..40 { assert_eq!(y.recv(10 * S).unwrap().len(), 1 << 20) }
    });
    // and nothing for a while closes it
    let Err(RecvError::Closed(c)) = x.recv(20 * S) else { panic!() };
    assert_eq!((c.code, c.reason.as_str()), (code::DONE, "idle"));
}

#[test]
fn who_may_connect() {
    // a peer that only dials
    let ((_, a), (pb, _b)) = pair(config(), Config { listen: None, ..config() });
    assert_eq!(a.connect(&pb.address(), None, 5 * S).err().unwrap().kind(), ErrorKind::Unsupported, "its Beacon has no q");
    // an app protocol it doesn't know is refused, not left hanging
    let ((pa, a), (pb, b)) = pair(config(), config());
    assert_eq!(a.connect(&pb.address(), Some("other"), 5 * S).err().unwrap().kind(), ErrorKind::ConnectionRefused);
    assert_eq!(a.connect(&pa.address(), None, 5 * S).err().unwrap().kind(), ErrorKind::InvalidInput, "ourselves");
    drop(b);
}

/// A dialer written from SPEC §16 alone, which can also lie. What it does with the hello is up to `sign` and `m1`.
mod raw {
    use corvax::bencode::{decode, dict, encode, Value};
    use corvax::crypto::Identity;
    use corvax_iroh::iroh::endpoint::{presets, Connection, ConnectionError, RecvStream, SendStream};
    use corvax_iroh::iroh::{Endpoint, EndpointAddr, EndpointId, RelayMode};

    pub async fn endpoint() -> Endpoint { Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled).bind().await.unwrap() }
    pub async fn dial(ep: &Endpoint, to: &corvax_iroh::Quic) -> Connection {
        let at = to.local_addresses().iter().fold(EndpointAddr::new(EndpointId::from_bytes(&to.endpoint_id()).unwrap()), |a, s| a.with_ip_addr(*s));
        ep.connect(at, b"cx/1").await.unwrap()
    }
    pub fn m1(k: &[u8; 32], to: &[u8; 32]) -> Vec<u8> { encode(&dict([("k", Value::from(&k[..])), ("n", vec![7u8; 32].into()), ("p", "app".into()), ("to", Value::from(&to[..]))])) }
    pub async fn put(s: &mut SendStream, kind: u8, d: &[u8]) { let _ = s.write_all(&[&(d.len() as u32).to_be_bytes()[..], &[kind], d].concat()).await; }
    async fn get(r: &mut RecvStream) -> Option<Vec<u8>> {
        let mut h = [0u8; 5];
        r.read_exact(&mut h).await.ok()?;
        let mut d = vec![0u8; u32::from_be_bytes(h[..4].try_into().unwrap()) as usize];
        r.read_exact(&mut d).await.ok()?;
        Some(d)
    }
    /// Say hello as `id`; `m3`: send this one instead. Gives the `app` stream and the m3 that was sent.
    pub async fn hello(ep: &Endpoint, c: &Connection, id: &Identity, m1: &[u8], m3: Option<Vec<u8>>) -> (Option<SendStream>, Vec<u8>, (SendStream, RecvStream)) {
        let (mut tx, mut rx) = c.open_bi().await.unwrap();
        tx.write_all(&[1]).await.unwrap();
        put(&mut tx, 1, m1).await;
        let m3 = match get(&mut rx).await {
            Some(m2) => {
                let n = decode(&m2).unwrap().get("n").unwrap().clone();
                let t = encode(&dict([("a", Value::from(&c.remote_id().as_bytes()[..])), ("d", Value::from(&ep.id().as_bytes()[..])), ("m", m1.to_vec().into()), ("n", n)]));
                m3.unwrap_or_else(|| encode(&dict([("sig", Value::from(&id.sign(&[&b"cx-quic-d"[..], &t].concat())[..]))])))
            }
            None => vec![],
        };
        put(&mut tx, 1, &m3).await;
        let mut app = c.open_bi().await.ok().map(|s| s.0);           // None: turned away already
        if let Some(a) = &mut app { let _ = a.write_all(&[0]).await; }
        (app, m3, (tx, rx))
    }
    pub async fn closed(c: &Connection) -> u64 {
        match tokio::time::timeout(std::time::Duration::from_secs(5), c.closed()).await { Ok(ConnectionError::ApplicationClosed(a)) => a.error_code.into_inner(), x => panic!("{x:?}") }
    }
}

#[test]
fn liars_and_garbage_are_turned_away() {
    let anchor = LocalAnchor::new();
    let (pb, b) = node(&anchor, config());
    let (me, victim) = (corvax::crypto::Identity::new(key()), corvax::crypto::Identity::new(key()));
    let to = corvax::text::key32(&pb.address()).unwrap();
    let good = raw::m1(&me.ed_pub, &to);
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let ep = raw::endpoint().await;
        // an honest one works, so the refusals below are for the reason each names
        let c = raw::dial(&ep, &b).await;
        let (mut app, m3, _cx) = raw::hello(&ep, &c, &me, &good, None).await;
        raw::put(app.as_mut().unwrap(), 0, b"hi").await;
        let l = b.accept_async().await.unwrap();
        assert_eq!(corvax::Connection::address(&*l), me.address());
        assert_eq!(l.recv_async().await.unwrap(), "hi".into());

        // claims an address it has no key for: nobody hears of it, and the victim's name isn't used for anything
        let c = raw::dial(&ep, &b).await;
        let _s = raw::hello(&ep, &c, &me, &raw::m1(&victim.ed_pub, &to), None).await;
        assert_eq!(raw::closed(&c).await, code::PROTOCOL as u64);
        // repeats an earlier hello word for word
        let c = raw::dial(&ep, &b).await;
        let _s = raw::hello(&ep, &c, &me, &good, Some(m3)).await;
        assert_eq!(raw::closed(&c).await, code::PROTOCOL as u64);
        // meant for someone else, and passed on to b
        let c = raw::dial(&ep, &b).await;
        let _s = raw::hello(&ep, &c, &me, &raw::m1(&me.ed_pub, &victim.ed_pub), None).await;
        assert_eq!(raw::closed(&c).await, code::REFUSED as u64);
        // not a hello at all
        let c = raw::dial(&ep, &b).await;
        let _s = raw::hello(&ep, &c, &me, b"hello?", None).await;
        assert_eq!(raw::closed(&c).await, code::PROTOCOL as u64);
        assert!(l.is_open(), "none of that touched the honest connection");

        // frames: too long (refused by its length, before the data), empty, of an unknown kind, text that isn't UTF-8
        for bad in [&[0u8, 0x10, 0, 1, 1][..], &[0, 0, 0, 0, 1], &[0, 0, 0, 1, 2, 65], &[0, 0, 0, 1, 0, 0xff]] {
            let c = raw::dial(&ep, &b).await;
            let (app, _, _cx) = raw::hello(&ep, &c, &me, &good, None).await;
            let l = b.accept_async().await.unwrap();
            app.unwrap().write_all(bad).await.unwrap();
            assert_eq!(raw::closed(&c).await, code::PROTOCOL as u64, "{bad:?}");
            assert_eq!(l.closed_async().await.code, code::PROTOCOL);
        }
    });
}

/// The other side hears the code, also when both were talking, and also on a busy computer.
#[test]
fn the_code_of_a_close_arrives() {
    let ((_, a), (pb, b)) = pair(config(), config());
    for i in 0..60 {
        let (x, y) = open(&a, &b, &pb.address(), Some("test"));
        let (closer, other) = if i % 2 == 0 { (&x, &y) } else { (&y, &x) };
        other.send("a question".into()).unwrap();
        assert_eq!(closer.recv(10 * S).unwrap(), "a question".into());
        closer.send("no".into()).unwrap();
        let code = [code::REFUSED, code::PROTOCOL, code::BUSY][i % 3];
        closer.close(code, "why");
        assert_eq!(other.recv(10 * S).unwrap(), "no".into());
        let Err(RecvError::Closed(c)) = other.recv(10 * S) else { panic!("not closed") };
        assert_eq!((c.code, c.reason.as_str()), (code, "why"), "round {i}");
    }
}
