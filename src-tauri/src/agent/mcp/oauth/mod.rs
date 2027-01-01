//! Signing in to a connector at its service (the web's `mcp/oauth*.py`):
//! in the browser, or with a client ID and secret the trader made there.
//!
//! - [`reach`]: which servers a sign-in may contact, and its requests.
//! - [`discovery`]: who signs people in for a connector, from its own refusal.
//! - [`party`]: whether two addresses of a sign-in are one service's.
//! - [`client`]: the program OpenAlgo signs in as, and its token requests.
//! - [`record`]: the sign-in as it is kept, sealed.
//! - [`flow`]: a sign-in in the browser, from the page it opens to Connect.
//! - [`tokens`]: the access a request sends, renewed, and signing out.
//! - [`words`]: what the trader is told.
//!
//! What holds throughout:
//!
//! - A connector whose server asked for no credential is asked nothing new.
//!   Discovery starts from that server's own refusal.
//! - A token goes to the connector address it was issued for and a client
//!   secret to the service it was made at, nowhere else. Every address a
//!   service names is checked as it is dialled, and no redirect is followed.
//! - The page the trader signs in at and the address that gives the access
//!   are one service's, and OpenAlgo names both.
//! - What was given under one login of the app is not saved under another,
//!   nor after a sign-out or a lock: it is ended at the service.
//! - A refresh token is marked as spent before it leaves, and a spent one is
//!   never sent again: a service that changes them with each use ends the
//!   whole sign-in when it sees one twice.
//! - No token, code, verifier or secret is logged or answered to a page, and
//!   neither are a service's own words, its short error code apart.

pub mod client;
pub mod discovery;
pub mod flow;
mod party;
pub mod reach;
pub mod record;
pub mod tokens;
pub mod words;
