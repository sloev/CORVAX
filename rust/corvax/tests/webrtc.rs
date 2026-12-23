//! WebRTC through the checks every transport must pass, between two peers on this machine, with an anchor in memory.
use corvax::conn::Transport;
use corvax::rtc::WebRtc;
use corvax::testing::{check_transport, LocalAnchor};
use corvax::{Event, Peer};
use std::time::Duration;

fn local(p: &Peer) { *p.0.rtc.ips.lock().unwrap() = vec![std::net::Ipv4Addr::LOCALHOST.into()] }

#[test]
fn webrtc_is_a_transport() {
    let anchor = LocalAnchor::new();
    let ((a, _ea), (b, _eb)) = (anchor.peer(), anchor.peer());
    local(&a); local(&b);
    let (ta, tb) = (WebRtc::new(&a), WebRtc::new(&b));
    assert!(ta.accept(Duration::ZERO).is_err(), "not listening");
    tb.listen(&["test"]);
    check_transport(&ta, &a.address(), &tb, &b.address(), false);
}

/// The calls and events of 0.2 still work, on both sides.
#[test]
fn the_old_calls_still_work() {
    let anchor = LocalAnchor::new();
    let ((a, ea), (b, eb)) = (anchor.peer(), anchor.peer());
    local(&a); local(&b);
    assert!(a.connect(&b.address()).is_err(), "b doesn't accept yet");
    b.accept();
    let conn = a.connect(&b.address()).unwrap();
    let next = |e: &std::sync::mpsc::Receiver<Event>| e.recv_timeout(Duration::from_secs(20)).unwrap();
    let Event::Open { from, conn: back } = next(&eb) else { panic!() };
    assert_eq!(from, a.address());
    conn.send_text("hi");
    let Event::Data { text, .. } = next(&eb) else { panic!() };
    assert_eq!(text.as_deref(), Some("hi"));
    back.send_bytes(&[1, 2]);
    let Event::Data { text: None, bytes, .. } = next(&ea) else { panic!() };
    assert_eq!(bytes, [1, 2]);
    conn.close();
    assert!(matches!(next(&eb), Event::Closed { .. }));
    assert!(matches!(next(&ea), Event::Closed { .. }));
}
