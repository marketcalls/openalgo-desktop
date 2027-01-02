//! The chat apps against a fake of each app: who is answered, what pairs an
//! account and what ends it. Nothing here reaches a real one.

mod bridge;
mod connecting;
mod deciding;
mod discord;
mod offered;
pub(crate) mod own_bots;
mod pairing;
mod questions;
mod sized;
mod slack;
pub(crate) mod telegram_kit;
mod whatsapp;
pub(crate) mod whatsapp_kit;
