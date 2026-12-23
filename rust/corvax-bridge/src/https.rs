//! CORVAX's requests to anchors, over HTTPS. Certificates are checked against built-in roots: Android's own store can't be
//! read from Rust without extra Java code.
use corvax::net::Net;
use std::io::{Error, Result};
use std::sync::Arc;
use std::time::Duration;

pub struct Https { http: reqwest::Client, rt: tokio::runtime::Handle }
impl Https {
    /// Call it on the async runtime that the requests may use.
    #[allow(deprecated)]            // the ring provider: the one iroh brings already
    pub fn new() -> Result<Https> {
        let roots = rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let tls = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions().map_err(Error::other)?.with_root_certificates(roots).with_no_client_auth();
        Ok(Https { http: reqwest::Client::builder().tls_backend_preconfigured(tls).build().map_err(Error::other)?, rt: tokio::runtime::Handle::current() })
    }
}
impl Net for Https {
    fn post(&self, url: &str, body: &[u8], within: Duration) -> Result<Vec<u8>> {
        self.rt.block_on(async {
            let r = self.http.post(url).header("content-type", "text/plain").body(body.to_vec()).timeout(within).send().await.map_err(Error::other)?;
            if !r.status().is_success() { return Err(Error::other(format!("HTTP {}", r.status()))) }
            Ok(r.bytes().await.map_err(Error::other)?.to_vec())
        })
    }
}
