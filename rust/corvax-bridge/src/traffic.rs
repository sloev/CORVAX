//! How much went each way in the last hour, for the app's charts. Only in memory, and only sizes.
use crate::grants::now;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};

/// Seconds in one point, and points in an hour.
const SLOT: u64 = 30;
const SLOTS: u64 = 120;

#[derive(Default)]
struct Point { slot: u64, received: u64, sent: u64 }

/// By grant. A slot without a point is time without a connection.
#[derive(Default)]
pub struct Traffic(HashMap<String, VecDeque<Point>>);
impl Traffic {
    /// Count bytes. With 0 and 0: connected, but silent.
    pub fn add(&mut self, grant: &str, received: usize, sent: usize) { self.at(now() / SLOT, grant, received, sent) }
    fn at(&mut self, slot: u64, grant: &str, received: usize, sent: usize) {
        if !self.0.contains_key(grant) { self.0.insert(grant.into(), VecDeque::new()); }
        let p = self.0.get_mut(grant).unwrap();
        // the clock may have been set back: what came later goes
        while p.back().is_some_and(|x| x.slot > slot) { p.pop_back(); }
        if p.back().is_none_or(|x| x.slot != slot) { p.push_back(Point { slot, ..Default::default() }) }
        while p.front().is_some_and(|x| x.slot + SLOTS <= slot) { p.pop_front(); }
        let x = p.back_mut().unwrap();
        x.received += received as u64;
        x.sent += sent as u64;
    }
    pub fn forget(&mut self, grant: &str) { self.0.remove(grant); }
    /// `{ seconds, slots, now, grants: { id: [[slot, received, sent], …] } }`
    pub fn json(&self) -> Value { self.json_at(now() / SLOT) }
    fn json_at(&self, slot: u64) -> Value {
        let grants: serde_json::Map<String, Value> = self.0.iter().map(|(id, p)| {
            (id.clone(), p.iter().filter(|x| x.slot + SLOTS > slot && x.slot <= slot).map(|x| json!([x.slot, x.received, x.sent])).collect())
        }).collect();
        json!({ "seconds": SLOT, "slots": SLOTS, "now": slot, "grants": grants })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_hour_with_gaps() {
        let mut t = Traffic::default();
        t.at(1000, "a", 5, 1);
        t.at(1000, "a", 5, 0);
        t.at(1003, "a", 0, 0);
        assert_eq!(t.json_at(1003)["grants"]["a"], json!([[1000, 10, 1], [1003, 0, 0]]));
        // an hour later the first is gone, also when nothing new came
        assert_eq!(t.json_at(1000 + SLOTS)["grants"]["a"], json!([[1003, 0, 0]]));
        t.at(1003 + SLOTS, "a", 1, 1);
        assert_eq!(t.0["a"].len(), 1);
        // the clock was set back
        t.at(50, "a", 2, 2);
        assert_eq!(t.json_at(50)["grants"]["a"], json!([[50, 2, 2]]));
        t.forget("a");
        assert_eq!(t.json_at(50)["grants"], json!({}));
    }
}
