//! Device sign-in's request windows (design section 8, revision M8), one
//! `server::ratelimit::Bucket::Device` each, at the web's values
//! (`blueprints/device_oauth.py`, `blueprints/devices.py`).
//!
//! Every window here counts requests, never failures: unknown device codes
//! and refresh tokens are counted on the caller's `ApiKeyFail` budget
//! instead, and a known credential's own window (`DeviceCodePoll`,
//! `Refresh`, `Revoke`) is charged only after it was found, under a keyed
//! digest (`middleware::keyed_limiter_key`), so a stranger can never spend
//! a valid credential's window.

use std::time::Duration;

const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3600);

/// One of device sign-in's windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeviceLimit {
    /// Discovery, per address (a tunnel caller has the resource guard only).
    Discovery,
    /// New sign-in requests per address, a minute and an hour.
    CodeMinute,
    CodeHour,
    /// New sign-in requests on the whole install.
    CodeInstall,
    /// One device code's polls, once the code is known.
    DeviceCodePoll,
    /// One refresh token's refreshes, once the token is known.
    Refresh,
    /// The app's own sign-outs: a known refresh token's, once it is found
    /// (keyed by its digest); anything else per address.
    Revoke,
    /// The session API, per signed-in user; the approval steps (lookup,
    /// confirmation, approve and deny) per user on each source.
    Catalogue,
    LookupMinute,
    LookupHour,
    Confirm,
    /// Approve and deny together.
    Decide,
    /// The device list and the sign-outs together.
    Manage,
    /// Saving the admin's switches.
    AdminSave,
}

impl DeviceLimit {
    /// Requests allowed in the window.
    pub fn limit(self) -> (usize, Duration) {
        match self {
            DeviceLimit::Discovery => (30, MINUTE),
            DeviceLimit::CodeMinute => (10, MINUTE),
            DeviceLimit::CodeHour => (30, HOUR),
            DeviceLimit::CodeInstall => (120, HOUR),
            DeviceLimit::DeviceCodePoll => (20, MINUTE),
            DeviceLimit::Refresh => (10, MINUTE),
            DeviceLimit::Revoke => (20, MINUTE),
            DeviceLimit::Catalogue => (60, MINUTE),
            DeviceLimit::LookupMinute => (10, MINUTE),
            DeviceLimit::LookupHour => (50, HOUR),
            DeviceLimit::Confirm => (5, MINUTE),
            DeviceLimit::Decide => (10, MINUTE),
            DeviceLimit::Manage => (30, MINUTE),
            DeviceLimit::AdminSave => (30, MINUTE),
        }
    }

    /// The window a known credential's request is charged to (`kind` of
    /// `service::CredentialWindow`).
    pub fn for_credential(kind: &str) -> DeviceLimit {
        match kind {
            "refresh" => DeviceLimit::Refresh,
            "revoke" => DeviceLimit::Revoke,
            _ => DeviceLimit::DeviceCodePoll,
        }
    }
}
