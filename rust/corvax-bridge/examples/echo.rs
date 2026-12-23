//! A peer that sends back what it gets, to try the bridge over the internet:  cargo run --example echo -- <folder for its key>
use corvax::{crypto::random, Identity, Peer};
use corvax_bridge::Https;
use corvax_iroh::{Config, Quic};
use std::{path::Path, sync::Arc, time::Duration};

const ANCHORS: &str = include_str!("../../../anchors.txt");
fn secret(dir: &Path, name: &str) -> std::io::Result<[u8; 32]> {
    let f = dir.join(name);
    if let Some(k) = std::fs::read(&f).ok().and_then(|b| b.try_into().ok()) { return Ok(k) }
    let k = random();
    std::fs::create_dir_all(dir)?;
    std::fs::write(&f, k)?;
    Ok(k)
}
#[tokio::main]
async fn main() -> std::io::Result<()> {
    let dir = std::env::args().nth(1).expect("usage: echo <folder for its key>");
    let dir = Path::new(&dir);
    let p = Peer::new(Identity::new(secret(dir, "seed")?), Arc::new(Https::new()?)).0;
    let me = p.clone();
    tokio::task::spawn_blocking(move || me.join(ANCHORS)).await?;
    let q = Quic::start(&p, secret(dir, "endpoint")?, Config { listen: Some(vec!["echo/1".into()]), ..Default::default() }).await?;
    let me = p.clone();
    tokio::task::spawn_blocking(move || me.publish(None)).await??;
    println!("Ready: {}", p.address());
    tokio::spawn(async move { loop { tokio::time::sleep(Duration::from_secs(1200)).await; let me = p.clone(); let _ = tokio::task::spawn_blocking(move || me.publish(None)).await; } });
    while let Ok(l) = q.accept_async().await {
        println!("connected: {}", l_address(&l));
        tokio::spawn(async move { while let Ok(m) = l.recv_async().await { if l.send_async(m).await.is_err() { break } } println!("gone: {}", l_address(&l)); });
    }
    Ok(())
}
fn l_address(l: &corvax_iroh::Link) -> String { corvax::conn::Connection::address(l).to_string() }
