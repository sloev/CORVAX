//! What the user allowed, and the one question that may be waiting (SPEC §17). No networking here.
use corvax::crypto::{random, sha256};
use corvax::text::{b64, hex};
use serde::{Deserialize, Serialize};
use std::io::Result;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const ANSWER_WITHIN: Duration = Duration::from_secs(120);
const FETCH_WITHIN: Duration = Duration::from_secs(300);
const QUIET: Duration = Duration::from_secs(60);

pub fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

/// Which website, which peer, which app protocol.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Who { pub origin: String, pub address: String, pub ap: String }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Grant {
    pub id: String,
    #[serde(flatten)]
    pub who: Who,
    /// SHA-256 of the token, in hex. The token itself is only with the page.
    token: String,
    /// Where the website is opened, as it said itself. Always on its own origin.
    #[serde(default)]
    pub page: Option<String>,
    pub made: u64,
    pub used: u64,
}
#[derive(Clone, Debug)]
pub struct Question { pub id: String, pub who: Who, ask: String, since: Instant }
struct Allowed { who: Who, ask: String, since: Instant }

#[derive(Debug, PartialEq, Eq)]
pub enum Asked { Waiting, Granted { id: String, token: String }, Refused, Busy }

pub struct Grants { file: PathBuf, all: Vec<Grant>, question: Option<Question>, allowed: Vec<Allowed>, refused: Vec<(String, Instant)> }
impl Grants {
    /// A file that can't be read counts as no grants: then every page asks again.
    pub fn open(file: PathBuf) -> Grants {
        let all = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Grants { file, all, question: None, allowed: vec![], refused: vec![] }
    }
    fn save(&self) -> Result<()> {
        let new = self.file.with_extension("new");
        std::fs::write(&new, serde_json::to_vec(&self.all)?)?;
        std::fs::rename(&new, &self.file)
    }
    pub fn all(&self) -> &[Grant] { &self.all }
    pub fn has(&self, id: &str) -> bool { self.all.iter().any(|g| g.id == id) }

    /// The grant that this token opens, for exactly this website, peer and app protocol.
    pub fn check(&mut self, who: &Who, token: &str) -> Option<String> {
        let hash = hex(&sha256(token.as_bytes()));
        let g = self.all.iter_mut().find(|g| g.token == hash && g.who == *who)?;
        g.used = now();
        let id = g.id.clone();
        let _ = self.save();
        Some(id)
    }
    /// Where this website wants to be opened from the app's list.
    pub fn opens(&mut self, id: &str, page: Option<String>) {
        let Some(g) = self.all.iter_mut().find(|g| g.id == id) else { return };
        if g.page != page { g.page = page; let _ = self.save(); }
    }
    fn tidy(&mut self) {
        self.allowed.retain(|a| a.since.elapsed() < FETCH_WITHIN);
        self.refused.retain(|r| r.1.elapsed() < QUIET);
        if let Some(q) = self.question.take_if(|q| q.since.elapsed() >= ANSWER_WITHIN) { self.refused.push((q.who.origin, Instant::now())) }
    }
    /// A page without a token: ask the user, or say what became of its question.
    pub fn ask(&mut self, who: &Who, ask: &str) -> Asked {
        self.tidy();
        if let Some(i) = self.allowed.iter().position(|a| a.who == *who && a.ask == ask) {
            self.allowed.remove(i);
            let token = b64(&random::<32>());
            // the same website may have lost its old token: one grant is enough
            self.all.retain(|g| g.who != *who);
            let g = Grant { id: hex(&random::<8>()), who: who.clone(), token: hex(&sha256(token.as_bytes())), page: None, made: now(), used: now() };
            let id = g.id.clone();
            self.all.push(g);
            let _ = self.save();
            return Asked::Granted { id, token };
        }
        if let Some(q) = &self.question { return if q.who == *who && q.ask == ask { Asked::Waiting } else { Asked::Busy } }
        if self.refused.iter().any(|r| r.0 == who.origin) { return Asked::Refused }
        self.question = Some(Question { id: hex(&random::<8>()), who: who.clone(), ask: ask.into(), since: Instant::now() });
        Asked::Waiting
    }
    pub fn question(&mut self) -> Option<Question> { self.tidy(); self.question.clone() }
    /// The user's answer. False when that question is no longer there.
    pub fn answer(&mut self, id: &str, allow: bool) -> bool {
        self.tidy();
        let Some(q) = self.question.take_if(|q| q.id == id) else { return false };
        if allow { self.allowed.push(Allowed { who: q.who, ask: q.ask, since: Instant::now() }) } else { self.refused.push((q.who.origin, Instant::now())) }
        true
    }
    pub fn remove(&mut self, id: &str) -> bool {
        let n = self.all.len();
        self.all.retain(|g| g.id != id);
        let _ = self.save();
        self.all.len() < n
    }
}
