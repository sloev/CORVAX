//! The peer at home for the Android test app: it answers the app, and does nothing else.
//!   corvax-echo [folder for its key]
use std::{path::PathBuf, time::Duration};

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let dir = std::env::args().nth(1).map(PathBuf::from).unwrap_or_else(|| std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(".config/corvax-echo"));
    let (peer, _quic) = corvax_test::echo(&dir).await?;
    let link = format!("{}/corvax-test/#{}", corvax_test::PAGE, peer.address());
    if let Ok(q) = qrcode::QrCode::new(&link) { println!("{}", q.render::<qrcode::render::unicode::Dense1x2>().build()) }
    println!("Ready. On the phone, open:\n{link}\n\nKeep this running during the test. Ctrl+C stops it.");
    loop {
        tokio::time::sleep(Duration::from_secs(1200)).await;
        let p = peer.clone();
        if let Ok(Err(e)) = tokio::task::spawn_blocking(move || p.publish(None)).await { eprintln!("couldn't renew the address: {e}") }
    }
}
