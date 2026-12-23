//! The app's core without Android, to try the page and the tests on a computer:  host <folder> [port]
use std::path::Path;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let mut a = std::env::args().skip(1);
    let dir = a.next().expect("usage: host <folder> [port]");
    let _node = corvax_test::Node::start(Path::new(&dir), a.next().and_then(|p| p.parse().ok()).unwrap_or(corvax_test::PORT)).await?;
    println!("ready");
    std::future::pending().await
}
