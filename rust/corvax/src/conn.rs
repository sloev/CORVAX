//! Connections on any transport (SPEC §16): what an app sees is the same over WebRTC (`rtc::WebRtc`) and QUIC (the
//! `corvax-iroh` crate). Blocking, like the rest of this crate. A connection proves who the other side is, and nothing
//! more: it is not friendship and gives no permission.
use std::io::Result;
use std::sync::Arc;
use std::time::Duration;

/// The largest message any transport takes. A connection may take less: see `Connection::max_message`.
pub const MAX_MESSAGE: usize = 1 << 20;
/// The longest close reason, in bytes of UTF-8. Longer ones are cut.
pub const MAX_REASON: usize = 128;

/// Close codes (SPEC §16). WebRTC carries none, so the other side sees `DONE` there.
pub mod code {
    pub const DONE: u32 = 0;
    /// Not this peer, not accepting, or an app protocol it doesn't know.
    pub const REFUSED: u32 = 1;
    /// Another connection between the same two peers took its place.
    pub const DUPLICATE: u32 = 2;
    pub const PROTOCOL: u32 = 3;
    /// Over a limit: try again later.
    pub const BUSY: u32 = 4;
}

/// One message on the `app` channel, always whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Data { Text(String), Binary(Vec<u8>) }
impl Data {
    pub fn as_bytes(&self) -> &[u8] { match self { Data::Text(s) => s.as_bytes(), Data::Binary(b) => b } }
    pub fn len(&self) -> usize { self.as_bytes().len() }
    pub fn is_empty(&self) -> bool { self.len() == 0 }
}
impl From<&str> for Data { fn from(s: &str) -> Self { Data::Text(s.into()) } }
impl From<String> for Data { fn from(s: String) -> Self { Data::Text(s) } }
impl From<Vec<u8>> for Data { fn from(b: Vec<u8>) -> Self { Data::Binary(b) } }
impl From<&[u8]> for Data { fn from(b: &[u8]) -> Self { Data::Binary(b.into()) } }

/// For transports: refuse a message that `send` doesn't take. An empty one is refused because some WebRTC libraries drop it.
pub fn check(m: &Data, max: usize) -> Result<()> {
    if (1..=max).contains(&m.len()) { return Ok(()) }
    Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("message of {} bytes: 1 to {max} here", m.len())))
}

/// How a connection ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Closed { pub code: u32, pub reason: String }
impl Closed {
    /// The reason is cut to `MAX_REASON` bytes, never inside a character.
    pub fn new(code: u32, reason: &str) -> Closed {
        let mut n = reason.len().min(MAX_REASON);
        while !reason.is_char_boundary(n) { n -= 1 }
        Closed { code, reason: reason[..n].into() }
    }
}
impl std::fmt::Display for Closed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "connection closed ({}{}{})", self.code, if self.reason.is_empty() { "" } else { ": " }, self.reason) }
}
impl std::error::Error for Closed {}
impl From<Closed> for std::io::Error { fn from(c: Closed) -> Self { std::io::Error::new(std::io::ErrorKind::ConnectionAborted, c) } }

/// Why `recv` returned no message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecvError { Timeout, Closed(Closed) }
impl std::fmt::Display for RecvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { match self { RecvError::Timeout => f.write_str("no message in time"), RecvError::Closed(c) => c.fmt(f) } }
}
impl std::error::Error for RecvError {}

/// How packets travel now. For display only: it may change while a connection is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Path { Direct, Relayed }

/// An open connection to a peer whose address is proven.
pub trait Connection: Send + Sync {
    /// The other side's CORVAX address.
    fn address(&self) -> &str;
    /// The app protocol it was opened for (SPEC §7, `ap`).
    fn ap(&self) -> Option<&str>;
    /// "webrtc" or "quic". For display only.
    fn transport(&self) -> &'static str;
    fn path(&self) -> Path;
    /// The current round trip, where the transport knows it.
    fn rtt(&self) -> Option<Duration> { None }
    /// The largest message `send` takes on this connection.
    fn max_message(&self) -> usize;
    /// Queue a message. Messages arrive whole and in order. Waits while too much is queued already. Fails when the
    /// message is empty or larger than `max_message` (the connection stays open) or the connection is closed. If the connection
    /// is lost, the last messages may or may not have arrived: an app that sends them again needs message IDs.
    fn send(&self, message: Data) -> Result<()>;
    /// The next message. After a close, the messages that had arrived come first, then `RecvError::Closed` every time.
    fn recv(&self, timeout: Duration) -> std::result::Result<Data, RecvError>;
    /// Close it. What was sent before is delivered first, if the other side takes it within 2 s. Returns at once.
    fn close(&self, code: u32, reason: &str);
}

/// A way to open connections by CORVAX address.
pub trait Transport: Send + Sync {
    /// "webrtc" or "quic".
    fn name(&self) -> &'static str;
    /// Connect to a peer, for the app protocol `ap` if given. `ErrorKind::ConnectionRefused` means that the peer said
    /// no: another transport won't change that.
    fn connect(&self, address: &str, ap: Option<&str>, timeout: Duration) -> Result<Arc<dyn Connection>>;
    /// The next connection a peer opened to us, or None when there was none in time. Only peers that asked for an app
    /// protocol we listen for get this far. Fails when this transport doesn't listen.
    fn accept(&self, timeout: Duration) -> Result<Option<Arc<dyn Connection>>>;
}
