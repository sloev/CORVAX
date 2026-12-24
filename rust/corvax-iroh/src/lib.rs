#![doc = include_str!("../README.md")]
mod hello;
mod link;
mod quic;
mod relays;
mod room;

pub use link::Link;
pub use quic::{Config, Network, Quic};
pub use relays::Relays;
pub use room::{Dropped, Message, Room, MAX_ROOM_MESSAGE};
/// For apps that already run an iroh endpoint of their own (`Quic::on`). Others never need it.
pub use iroh;
