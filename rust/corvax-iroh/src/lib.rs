#![doc = include_str!("../README.md")]
mod hello;
mod link;
mod quic;

pub use link::Link;
pub use quic::{Config, Network, Quic};
/// For apps that already run an iroh endpoint of their own (`Quic::on`). Others never need it.
pub use iroh;
