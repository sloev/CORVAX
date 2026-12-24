//! Keeps iroh's network checks small. Every 20 to 26 s an iroh endpoint measures the network, and up to at least iroh
//! 1.7 it opens a new QUIC connection to every relay it knows for that, about 12 MB an hour with the public ones.
use iroh::endpoint::{default_relay_mode, RelayStatus};
use iroh::{Endpoint, RelayConfig, RelayMap, RelayMode, RelayUrl, Watcher};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::{sleep, Instant};

/// Long enough for one check that sees every relay.
const LOOK: Duration = Duration::from_secs(40);
/// Look whether another relay is closer now. A device that moved far keeps its relay until then.
const AGAIN: Duration = Duration::from_secs(3600);

/// The relays an endpoint may use. While it is connected to one, it knows only that one, so that its checks reach no
/// others. Peers on other relays are still reached: their address says which relay. `Quic::start` does this by itself.
/// With `Quic::on`, build the endpoint with `relay_mode(relays.mode())` and call `follow`.
#[derive(Clone, Debug)]
pub struct Relays { map: RelayMap, all: Arc<Vec<Arc<RelayConfig>>>, look: Arc<Notify> }

/// iroh's public relays.
impl Default for Relays { fn default() -> Self { Self::new(default_relay_mode().relay_map()) } }
impl Relays {
    pub fn new(map: RelayMap) -> Self { Relays { all: Arc::new(map.relays()), map, look: Arc::default() } }
    /// For the endpoint's builder. It shares the list with us.
    pub fn mode(&self) -> RelayMode { RelayMode::Custom(self.map.clone()) }
    /// The network changed: consider every relay again.
    pub fn look_again(&self) { self.everything(); self.look.notify_one() }
    /// Do it, until the endpoint is gone. Call it once, on an async runtime.
    pub fn follow(&self, ep: &Endpoint) {
        let (me, mut status) = (self.clone(), ep.home_relay_status());
        tokio::spawn(async move {
            let mut look = Instant::now();                      // until then, every relay counts
            loop {
                let home = connected(&status.get());
                let wait = match home {
                    Some(_) if Instant::now() < look => look - Instant::now(),
                    Some(home) => { me.only(&home); AGAIN }
                    None => { me.everything(); AGAIN }
                };
                tokio::select! {
                    r = status.updated() => if r.is_err() { return },
                    _ = me.look.notified() => look = Instant::now() + LOOK,
                    _ = sleep(wait) => if wait == AGAIN { me.everything(); look = Instant::now() + LOOK },
                }
            }
        });
    }
    fn only(&self, home: &RelayUrl) { for u in self.map.urls::<Vec<_>>() { if u != *home { self.map.remove(&u); } } }
    fn everything(&self) { for r in self.all.iter() { self.map.insert(r.url.clone(), r.clone()); } }
}
fn connected(s: &[RelayStatus]) -> Option<RelayUrl> { s.iter().find(|s| s.is_connected()).map(|s| s.url().clone()) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_relay_and_all_again() {
        let r = Relays::new(RelayMap::try_from_iter(["https://a.example", "https://b.example", "https://c.example"]).unwrap());
        let RelayMode::Custom(seen) = r.mode() else { panic!() };
        let b: RelayUrl = "https://b.example".parse().unwrap();
        r.only(&b);
        assert_eq!(seen.urls::<Vec<_>>(), [b]);
        r.look_again();
        assert_eq!(seen.len(), 3);
    }
}
