//! How much went each way, for the app's charts: the last hour, and the last minute in more detail. Only in memory, and only sizes.
use crate::grants::now;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};

#[derive(Default)]
struct Point { slot: u64, received: u64, sent: u64 }

/// Points by grant. A slot without a point is time without a connection, or without traffic.
struct Ring { seconds: u64, slots: u64, grants: HashMap<String, VecDeque<Point>> }
impl Ring {
    fn new(seconds: u64, slots: u64) -> Ring { Ring { seconds, slots, grants: HashMap::new() } }
    fn at(&mut self, slot: u64, grant: &str, received: usize, sent: usize) {
        if !self.grants.contains_key(grant) { self.grants.insert(grant.into(), VecDeque::new()); }
        let p = self.grants.get_mut(grant).unwrap();
        // the clock may have been set back: what came later goes
        while p.back().is_some_and(|x| x.slot > slot) { p.pop_back(); }
        if p.back().is_none_or(|x| x.slot != slot) { p.push_back(Point { slot, ..Default::default() }) }
        while p.front().is_some_and(|x| x.slot + self.slots <= slot) { p.pop_front(); }
        let x = p.back_mut().unwrap();
        x.received += received as u64;
        x.sent += sent as u64;
    }
    /// `{ seconds, slots, now, grants: { id: [[slot, received, sent], …] } }`
    fn json(&self, slot: u64) -> Value {
        let grants: serde_json::Map<String, Value> = self.grants.iter().map(|(id, p)| {
            (id.clone(), p.iter().filter(|x| x.slot + self.slots > slot && x.slot <= slot).map(|x| json!([x.slot, x.received, x.sent])).collect())
        }).collect();
        json!({ "seconds": self.seconds, "slots": self.slots, "now": slot, "grants": grants })
    }
}

pub struct Traffic { hour: Ring, minute: Ring }
impl Default for Traffic { fn default() -> Traffic { Traffic { hour: Ring::new(30, 120), minute: Ring::new(1, 60) } } }
impl Traffic {
    /// Count bytes. With 0 and 0: connected, but silent.
    pub fn add(&mut self, grant: &str, received: usize, sent: usize) {
        let now = now();
        for r in [&mut self.hour, &mut self.minute] { r.at(now / r.seconds, grant, received, sent) }
    }
    pub fn forget(&mut self, grant: &str) { self.hour.grants.remove(grant); self.minute.grants.remove(grant); }
    /// `{ hour, minute }`, see [`Ring::json`].
    pub fn json(&self) -> Value { let now = now(); json!({ "hour": self.hour.json(now / self.hour.seconds), "minute": self.minute.json(now / self.minute.seconds) }) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_hour_with_gaps() {
        let mut r = Ring::new(30, 120);
        r.at(1000, "a", 5, 1);
        r.at(1000, "a", 5, 0);
        r.at(1003, "a", 0, 0);
        assert_eq!(r.json(1003)["grants"]["a"], json!([[1000, 10, 1], [1003, 0, 0]]));
        // an hour later the first is gone, also when nothing new came
        assert_eq!(r.json(1000 + 120)["grants"]["a"], json!([[1003, 0, 0]]));
        r.at(1003 + 120, "a", 1, 1);
        assert_eq!(r.grants["a"].len(), 1);
        // the clock was set back
        r.at(50, "a", 2, 2);
        assert_eq!(r.json(50)["grants"]["a"], json!([[50, 2, 2]]));
    }
    #[test]
    fn both_count_and_both_forget() {
        let mut t = Traffic::default();
        t.add("a", 3, 4);
        for part in ["hour", "minute"] { let j = t.json(); let p = &j[part]["grants"]["a"][0]; assert_eq!((&p[1], &p[2]), (&json!(3), &json!(4))) }
        t.forget("a");
        for part in ["hour", "minute"] { assert_eq!(t.json()[part]["grants"], json!({})) }
    }
}
