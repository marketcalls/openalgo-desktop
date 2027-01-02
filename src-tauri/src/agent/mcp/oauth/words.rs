//! What the trader is told of a connector's sign-in.

use crate::agent::reply::Refusal;

pub const NOT_OFFERED: &str =
    "This server does not offer a sign-in OpenAlgo can use. Add its key as a header instead.";
pub const NO_REGISTRATION: &str = "This server only signs in programs made at the service before. Use your own OAuth client, created at the service, or add its key as a header instead.";
pub const NOT_IN_BROWSER: &str = "This server does not offer a sign-in in the browser. Choose Auto-connect with a client ID and secret you created at the service.";
pub const NO_OWN_ACCESS: &str = "This server does not say where OpenAlgo gets access with a client ID and secret. Add its key as a header instead.";
pub const NEEDS_SECRET: &str =
    "Enter the client ID and the client secret you created at the service.";
pub const BAD_CLIENT_ID: &str = "Enter your OAuth client's ID as the service shows it.";
pub const BAD_CLIENT_SECRET: &str = "The client secret must be the text the service shows.";
pub const UNREACHABLE: &str = "OpenAlgo could not reach the sign-in service. Try again.";
pub const GONE: &str = "This sign-in is not there any more. Start it again.";
pub const CANCELLED: &str = "Sign-in cancelled.";
pub const EXPIRED: &str = "The sign-in took too long. Start it again.";
pub const NOT_APPROVED: &str = "The sign-in was not approved.";
pub const NOT_SAVED: &str = "OpenAlgo could not save this sign-in. Start it again.";
pub const SIGNED_OUT_MEANWHILE: &str =
    "OpenAlgo was locked or signed out meanwhile, so nothing was saved. Start again.";
pub const PLAIN_HTTP: &str = "A sign-in comes back to OpenAlgo with a secret in the address, so from another computer it needs https. Open OpenAlgo at its https address, or sign in on the computer it runs on.";

/// The pages the browser sees when it comes back.
pub const PAGE_BACK: &str =
    "You can close this tab and go back to OpenAlgo, where you finish connecting.";
pub const PAGE_REFUSED: &str = "The sign-in was not approved. You can close this tab.";
pub const PAGE_INVALID: &str = "This sign-in has ended or is not one OpenAlgo started here. Go back to OpenAlgo and start it again.";

/// What the service said no to, its own short code apart never in its words.
pub fn refused_by(title: &str, step: &str, status: u16, code: Option<&str>) -> Refusal {
    let code = code.map_or_else(String::new, |code| format!(", {}", code));
    Refusal::new(
        422,
        format!(
            "{} refused {} (HTTP {}{}). Start the sign-in again.",
            title, step, status, code
        ),
        None,
    )
}

/// A saved client of the trader's own is not sent to another service.
pub fn other_service(made_at: &str, now: &str) -> String {
    format!(
        "Your OAuth client was created at {}, but this connector now signs in at {}. Enter your OAuth client for {} on its Configuration tab, then sign in again.",
        made_at, now, now
    )
}

/// The page the trader would sign in at and the address the access would be
/// fetched from are two parties.
pub fn two_services(page: &str, token: &str) -> String {
    format!(
        "It asks you to sign in at {} and would send the access to {}. OpenAlgo does not connect the two.",
        page, token
    )
}

/// The same, for the address OpenAlgo would make itself known at.
pub fn two_registrations(service: &str, registration: &str) -> String {
    format!(
        "It asks you to sign in at {} and would register OpenAlgo at {}. OpenAlgo does not connect the two.",
        service, registration
    )
}

pub fn conflict(message: &str) -> Refusal {
    Refusal::new(409, message, None)
}
