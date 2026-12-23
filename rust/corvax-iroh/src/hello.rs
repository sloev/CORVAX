//! The wire format of SPEC §16: the Beacon field `q`, the signed hello, and frames. No I/O here except reading and
//! writing frames, so every rule can be tested by itself.
use corvax::bencode::{decode, dict, encode, Value};
use corvax::crypto::{random, verify, Identity};
use corvax::text::{b64, unb64};
use corvax::Beacon;
use iroh::endpoint::{RecvStream, SendStream};
use iroh::{EndpointId, SecretKey};

pub const CX: u8 = 1;
pub const APP: u8 = 0;
pub const TEXT: u8 = 0;
pub const BINARY: u8 = 1;
pub const MAX_HELLO: usize = 1024;
const MAX_AP: usize = 32;

/// `q`: "this endpoint is `address`'s", signed by the endpoint.
pub fn advertise(endpoint: &SecretKey, ed_pub: &[u8; 32]) -> String {
    let sig = endpoint.sign(&[b"cx-quic".as_slice(), ed_pub].concat());
    b64(&[endpoint.public().as_bytes().as_slice(), &sig.to_bytes()].concat())
}
/// The endpoint a Beacon names, if that endpoint signed this very address.
pub fn endpoint_of(b: &Beacon) -> Option<EndpointId> {
    b.field("q").iter().find_map(|q| {
        let raw = unb64(q).filter(|r| r.len() == 96)?;
        verify(&raw[..32], &raw[32..], &[b"cx-quic".as_slice(), &b.key].concat()).then(|| EndpointId::from_bytes(raw[..32].try_into().unwrap()).ok()).flatten()
    })
}

/// The dialer's first message, as read by the acceptor.
#[derive(Debug, Clone, PartialEq)]
pub struct First { pub from: [u8; 32], pub to: [u8; 32], pub purpose: String, pub ap: Option<String>, raw: Vec<u8> }
/// The dialer's side of a hello.
pub struct Dialer { to: [u8; 32], endpoints: Endpoints, pub m1: Vec<u8> }
/// Both endpoint IDs as our own QUIC connection knows them.
#[derive(Clone, Copy, Debug)]
pub struct Endpoints { pub dialer: EndpointId, pub acceptor: EndpointId }

fn transcript(e: &Endpoints, m1: &[u8], n: &[u8]) -> Vec<u8> {
    encode(&dict([("a", Value::from(&e.acceptor.as_bytes()[..])), ("d", Value::from(&e.dialer.as_bytes()[..])), ("m", m1.to_vec().into()), ("n", Value::from(n))]))
}
fn key(v: Option<&Value>) -> Option<[u8; 32]> { v?.bytes()?.try_into().ok() }

impl Dialer {
    pub fn new(me: &Identity, to: [u8; 32], ap: Option<&str>, endpoints: Endpoints) -> Dialer { Self::with(me, to, ap, endpoints, random()) }
    fn with(me: &Identity, to: [u8; 32], ap: Option<&str>, endpoints: Endpoints, n: [u8; 32]) -> Dialer {
        let mut f = vec![("k", Value::from(&me.ed_pub[..])), ("n", Value::from(&n[..])), ("p", "app".into()), ("to", Value::from(&to[..]))];
        if let Some(ap) = ap { f.push(("ap", ap.into())) }
        let mut m = std::collections::BTreeMap::new();
        for (k, v) in f { m.insert(k.as_bytes().to_vec(), v); }
        Dialer { to, endpoints, m1: encode(&Value::Dict(m)) }
    }
    /// Check m2 and make m3. None: the other side didn't prove that it is the peer we dialled.
    pub fn finish(&self, me: &Identity, m2: &[u8]) -> Option<Vec<u8>> {
        let m = decode(m2)?;
        let n = key(m.get("n"))?;
        let t = transcript(&self.endpoints, &self.m1, &n);
        if !verify(&self.to, m.get("sig")?.bytes()?, &[b"cx-quic-a".as_slice(), &t].concat()) { return None }
        Some(encode(&dict([("sig", Value::from(&me.sign(&[b"cx-quic-d".as_slice(), &t].concat())[..]))])))
    }
}
impl First {
    pub fn read(m1: &[u8]) -> Option<First> {
        let m = decode(m1)?;
        key(m.get("n"))?;
        let ap = match m.get("ap") { Some(a) => Some(a.str().filter(|a| (1..=MAX_AP).contains(&a.len()))?.to_string()), None => None };
        Some(First { from: key(m.get("k"))?, to: key(m.get("to"))?, purpose: m.get("p")?.str()?.into(), ap, raw: m1.to_vec() })
    }
    /// m2, and what `check` needs to verify the answer.
    pub fn answer(&self, me: &Identity, e: &Endpoints) -> (Vec<u8>, Vec<u8>) { self.answer_with(me, e, random()) }
    fn answer_with(&self, me: &Identity, e: &Endpoints, n: [u8; 32]) -> (Vec<u8>, Vec<u8>) {
        let t = transcript(e, &self.raw, &n);
        let sig = me.sign(&[b"cx-quic-a".as_slice(), &t].concat());
        (encode(&dict([("n", Value::from(&n[..])), ("sig", Value::from(&sig[..]))])), t)
    }
    /// Is m3 signed by the address that m1 claims?
    pub fn check(&self, transcript: &[u8], m3: &[u8]) -> bool {
        decode(m3).and_then(|m| m.get("sig").and_then(Value::bytes).map(|s| verify(&self.from, s, &[b"cx-quic-d".as_slice(), transcript].concat()))).unwrap_or(false)
    }
}

/// Why no frame could be read.
#[derive(Debug, PartialEq)]
pub enum FrameError { End, Lost, Bad }

pub fn frame(kind: u8, data: &[u8]) -> Vec<u8> { [&(data.len() as u32).to_be_bytes()[..], &[kind], data].concat() }
pub async fn write_frame(s: &mut SendStream, kind: u8, data: &[u8]) -> Result<(), FrameError> { s.write_all(&frame(kind, data)).await.map_err(|_| FrameError::Lost) }
/// The next frame, `max` bytes at most. The length is checked before anything is read or allocated for it.
pub async fn read_frame(s: &mut RecvStream, max: usize) -> Result<(u8, Vec<u8>), FrameError> {
    use iroh::endpoint::ReadExactError;
    let mut head = [0u8; 5];
    match s.read_exact(&mut head).await {
        Ok(()) => {}
        Err(ReadExactError::FinishedEarly(0)) => return Err(FrameError::End),
        Err(ReadExactError::FinishedEarly(_)) => return Err(FrameError::Bad),
        Err(_) => return Err(FrameError::Lost),
    }
    let len = u32::from_be_bytes(head[..4].try_into().unwrap()) as usize;
    if len == 0 || len > max || head[4] > BINARY { return Err(FrameError::Bad) }
    let mut data = vec![0u8; len];
    match s.read_exact(&mut data).await {
        Ok(()) => Ok((head[4], data)),
        Err(ReadExactError::FinishedEarly(_)) => Err(FrameError::Bad),
        Err(_) => Err(FrameError::Lost),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use corvax::text::{hex, unhex};

    /// The example in SPEC.md, read from the file: this code makes and accepts the same bytes.
    fn example(name: &str) -> String {
        let spec = include_str!("../../../SPEC.md");
        let block = spec.split("**Example**").nth(1).unwrap().split("```").nth(1).unwrap();
        let mut out = String::new();
        let mut on = false;
        for l in block.lines() {
            if let Some(rest) = l.strip_prefix(name).filter(|r| r.starts_with("  ")) { on = true; out += rest.trim() }
            else if on && l.starts_with("      ") { out += l.trim() }
            else { on = false }
        }
        assert!(!out.is_empty(), "{name}");
        out
    }
    fn ends() -> (Identity, Identity, SecretKey, SecretKey, Endpoints) {
        let (d, a) = (SecretKey::from_bytes(&[3; 32]), SecretKey::from_bytes(&[4; 32]));
        let e = Endpoints { dialer: d.public(), acceptor: a.public() };
        (Identity::new([1; 32]), Identity::new([2; 32]), d, a, e)
    }

    #[test]
    fn the_example_in_the_spec() {
        let (me, them, _, a, e) = ends();
        assert_eq!(hex(&me.ed_pub), example("ed_pub D"));
        assert_eq!(hex(e.acceptor.as_bytes()), example("endpoint A"));
        assert_eq!(advertise(&a, &them.ed_pub), example("q of A (b64)"));
        let d = Dialer::with(&me, them.ed_pub, None, e, [5; 32]);
        assert_eq!(hex(&d.m1), example("m1"));
        let first = First::read(&d.m1).unwrap();
        let (m2, t) = first.answer_with(&them, &e, [6; 32]);
        assert_eq!(hex(&m2), example("m2"));
        let m3 = d.finish(&me, &m2).unwrap();
        assert_eq!(hex(&m3), example("m3"));
        assert!(first.check(&t, &m3));
        assert_eq!(hex(&frame(TEXT, b"hi")), example("frame \"hi\""));
        assert!(unhex(&example("m1")).is_some());
    }

    #[test]
    fn a_copied_beacon_field_is_worthless() {
        let (me, them, _, a, e) = ends();
        let q = advertise(&a, &them.ed_pub);
        let theirs = Beacon::make(&them, &[("q", q.clone())], 1).unwrap();
        assert_eq!(endpoint_of(&theirs), Some(e.acceptor));
        assert_eq!(endpoint_of(&Beacon::make(&me, &[("q", q)], 1).unwrap()), None, "copied into another peer's Beacon");
        for bad in ["", "AAAA", "not base64!"] { assert_eq!(endpoint_of(&Beacon::make(&them, &[("q", bad.into())], 1).unwrap()), None) }
    }

    #[test]
    fn a_hello_counts_once_for_these_two() {
        let (me, them, d, a, e) = ends();
        let dialer = Dialer::new(&me, them.ed_pub, Some("test"), e);
        let first = First::read(&dialer.m1).unwrap();
        assert_eq!((first.from, first.to, first.ap.as_deref()), (me.ed_pub, them.ed_pub, Some("test")));
        let (m2, t) = first.answer(&them, &e);
        let m3 = dialer.finish(&me, &m2).unwrap();
        assert!(first.check(&t, &m3));

        // replayed: the acceptor's random bytes are new
        let (m2b, tb) = first.answer(&them, &e);
        assert!(!first.check(&tb, &m3));
        // replayed the other way: the dialer's are new
        assert!(Dialer::new(&me, them.ed_pub, Some("test"), e).finish(&me, &m2).is_none());
        // passed on by someone in the middle: another endpoint on either side
        let middle = SecretKey::from_bytes(&[9; 32]).public();
        for x in [Endpoints { dialer: middle, ..e }, Endpoints { acceptor: middle, ..e }] {
            let (m2, _) = first.answer(&them, &x);
            assert!(dialer.finish(&me, &m2).is_none());
        }
        // someone else answers, or claims to be the dialer
        let eve = Identity::new([7; 32]);
        assert!(dialer.finish(&me, &first.answer(&eve, &e).0).is_none());
        assert!(!first.check(&tb, &dialer.finish(&eve, &m2b).unwrap()), "signed by eve, claimed by me");
        // the two signatures can't stand in for each other
        assert!(!first.check(&t, &m2));
        let _ = (d, a);
    }

    #[test]
    fn malformed_hellos() {
        let (me, them, _, _, e) = ends();
        let d = Dialer::new(&me, them.ed_pub, None, e);
        for bad in [&b""[..], b"de", b"i1e", &d.m1[..d.m1.len() - 1]] { assert!(First::read(bad).is_none()); assert!(d.finish(&me, bad).is_none()) }
        let long = Dialer::new(&me, them.ed_pub, Some(&"x".repeat(33)), e);
        assert!(First::read(&long.m1).is_none(), "ap over 32 characters");
    }
}
