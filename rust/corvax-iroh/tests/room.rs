//! Three peers in one room on this machine, and a fourth that breaks the rules.
use corvax::conn::RecvError;
use corvax::testing::LocalAnchor;
use corvax::topic::topic_id;
use corvax::Peer;
use corvax_iroh::iroh::{endpoint::presets, Endpoint, EndpointAddr, EndpointId, RelayMode};
use corvax_iroh::{Config, Network, Quic, Room, MAX_ROOM_MESSAGE};
use std::time::Duration;

const S: Duration = Duration::from_secs(1);
fn node(anchor: &LocalAnchor, known: &[&Quic]) -> (Peer, Quic) {
    let (p, _) = anchor.peer();
    let q = Quic::bind(&p, corvax::crypto::random(), Config { network: Network::Loopback, listen: Some(vec![]), ..Default::default() }).unwrap();
    p.publish(None).unwrap();
    for k in known { k.add_route(q.endpoint_id(), &q.local_addresses()); q.add_route(k.endpoint_id(), &k.local_addresses()); }
    (p, q)
}
fn gets(r: &Room, from: &Peer, body: &[u8]) {
    let m = r.recv(15 * S).unwrap();
    assert_eq!((m.from, m.body.as_slice()), (from.address(), body));
}

#[test]
fn three_peers_and_a_late_one() {
    let anchor = LocalAnchor::new();
    let (pa, a) = node(&anchor, &[]);
    let (pb, b) = node(&anchor, &[&a]);
    let (pc, c) = node(&anchor, &[&a, &b]);
    let (ra, rb) = (a.join("The Plaza").unwrap(), b.join("  the plaza ").unwrap());
    assert!(ra.joined(20 * S) && rb.joined(20 * S));
    ra.send(b"early").unwrap();
    gets(&rb, &pa, b"early");

    // one that comes late: from now on it gets everything, but nothing from before
    let rc = c.join("the plaza").unwrap();
    assert!(rc.joined(20 * S));
    assert_eq!(rc.members().len(), 2);
    assert!(rc.members().contains(&pa.address()) && rc.members().contains(&pb.address()));
    let big = vec![7u8; MAX_ROOM_MESSAGE];
    rb.send(&big).unwrap();
    gets(&ra, &pb, &big);
    gets(&rc, &pb, &big);
    rc.send(b"hi all").unwrap();
    gets(&ra, &pc, b"hi all");
    gets(&rb, &pc, b"hi all");
    assert_eq!(rc.recv(S / 5), Err(RecvError::Timeout), "neither its own message nor an old one");
    assert!(rc.send(&vec![0; MAX_ROOM_MESSAGE + 1]).is_err() && rc.send(b"").is_err());

    // one leaves: it is taken off the list, and the others go on
    rb.leave();
    let left = corvax::topic::find(&anchor, "", &[topic_id("the plaza").unwrap()], corvax::peer::now_ms(), S).unwrap();
    assert!(left.len() == 2 && left.iter().all(|r| r.k != pb.0.id.ed_pub));
    std::thread::sleep(S);
    ra.send(b"after").unwrap();
    gets(&rc, &pa, b"after");
    // and it can come back
    let rb = b.join("the plaza").unwrap();
    assert!(rb.joined(20 * S));
    ra.send(b"welcome back").unwrap();
    gets(&rb, &pa, b"welcome back");
}

/// A member without this crate's checks, which sends whatever it likes.
#[test]
fn bad_messages_never_reach_the_app() {
    use corvax::bencode::{dict, encode, Value};
    use corvax::crypto::Identity;
    let anchor = LocalAnchor::new();
    let (_pa, a) = node(&anchor, &[]);
    let ra = a.join("room").unwrap();
    let t = topic_id("room").unwrap();
    let (eve, victim) = (Identity::generate(), Identity::generate());
    let now = corvax::peer::now_ms();
    // as SPEC §16 says it, written again here
    let make = |sign: &Identity, from: &Identity, id: u8, ts: u64, body: &[u8]| {
        let f = |extra: (&'static str, Value)| encode(&dict([("b", Value::from(body)), ("f", Value::from(&from.ed_pub[..])), ("i", Value::from(&[id; 16][..])), ("ts", Value::Int(ts as i64)), extra]));
        let sig = sign.sign(&[&b"cx-gm"[..], &f(("t", Value::from(&t[..])))].concat());
        f(("s", Value::from(&sig[..])))
    };
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let ep = Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled).bind().await.unwrap();
        let g = iroh_gossip::Gossip::builder().alpn("cx-gossip/1").max_message_size(MAX_ROOM_MESSAGE + 1024).spawn(ep.clone());
        let id = EndpointId::from_bytes(&a.endpoint_id()).unwrap();
        let known = corvax_iroh::iroh::address_lookup::memory::MemoryLookup::new();
        known.add_endpoint_info(a.local_addresses().iter().fold(EndpointAddr::new(id), |x, s| x.with_ip_addr(*s)));
        ep.address_lookup().unwrap().add(known);
        let mut topic = tokio::time::timeout(10 * S, g.subscribe_and_join(t.into(), vec![id])).await.unwrap().unwrap();
        for m in [
            make(&eve, &victim, 1, now, b"I am the victim"),
            make(&eve, &eve, 2, now - 301_000, b"old"),
            make(&eve, &eve, 3, now, &vec![0; MAX_ROOM_MESSAGE + 1]),
            make(&eve, &eve, 4, now, b"fine"),
            [make(&eve, &eve, 4, now, b"fine"), vec![]].concat(),
        ] { topic.broadcast(m.into()).await.unwrap() }
        for i in 0..35 { topic.broadcast(make(&eve, &eve, 100 + i, now, b"spam").into()).await.unwrap() }
        let mut got = vec![];
        while let Ok(Some(m)) = tokio::time::timeout(2 * S, ra.recv_async()).await { assert_eq!(m.from, eve.address()); got.push(m.body) }
        assert_eq!((got.len(), got.iter().filter(|b| *b == b"fine").count(), got.iter().filter(|b| *b == b"spam").count()), (30, 1, 29));
        let d = ra.dropped();
        assert_eq!((d.forged, d.old, d.large, d.fast, d.unread), (1, 1, 1, 6, 0), "{d:?}");
    });
}
