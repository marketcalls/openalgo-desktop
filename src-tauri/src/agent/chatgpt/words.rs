//! What a trader reads about the ChatGPT sign-in (the web's sentences in
//! `chatgpt_oauth.py`), and whether the same request may work later.

/// Why a step did not work: a sentence for the trader, never a status code
/// or an address (those go to the log).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refused {
    pub message: &'static str,
    /// A network, server or storage failure: it says nothing about the
    /// sign-in itself, so the same request may be accepted later.
    pub transient: bool,
}

const fn lasting(message: &'static str) -> Refused {
    Refused {
        message,
        transient: false,
    }
}

const fn passing(message: &'static str) -> Refused {
    Refused {
        message,
        transient: true,
    }
}

// No usable sign-in.
pub const SIGN_IN: Refused = lasting(crate::agent::plan::NOT_SIGNED_IN);
pub const CONSENT: Refused = lasting(
    "ChatGPT plan usage is not allowed for OpenAlgo. Sign in with ChatGPT again in agent settings and allow plan usage.",
);
pub const SIGN_IN_AGAIN: Refused =
    lasting("ChatGPT ended this sign-in. Sign in with ChatGPT again in agent settings.");
pub const UNREADABLE: Refused = lasting(
    "The saved ChatGPT sign-in could not be read. Sign in with ChatGPT again in agent settings.",
);

// Where a sign-in may start.
/// The desktop build: there is always a window on the computer itself.
pub const ON_THE_COMPUTER: &str = "Sign in with ChatGPT can only start on the computer OpenAlgo runs on. Open OpenAlgo there and sign in with ChatGPT in agent settings.";
/// The server build: the sign-in tool runs on the trader's own computer.
pub const WITH_THE_TOOL: &str = "Sign in with ChatGPT can only start from a browser on the computer running OpenAlgo. Sign in on your own computer with the OpenAlgo sign-in tool, then transfer the sign-in to this server.";

// The sign-in in flight.
pub const PREPARING: &str = "Preparing the ChatGPT sign-in...";
pub const EXPIRED: &str = "The ChatGPT sign-in expired before it finished. Start again.";
pub const CANCELLED: &str = "Sign-in cancelled.";
pub const LISTENER_FAILED: Refused = lasting(
    "OpenAlgo could not open a local port for the ChatGPT sign-in. Close other programs that are signing in to ChatGPT and try again.",
);
pub const NOT_APPROVED: Refused =
    lasting("ChatGPT sign-in was not approved. You can start again from agent settings.");
pub const REGISTRATION_INCOMPLETE: Refused =
    lasting("ChatGPT did not finish registering OpenAlgo. Start the sign-in again.");
pub const REGISTRATION_MISMATCH: Refused =
    lasting("ChatGPT answered for a different OpenAlgo registration. Start the sign-in again.");
pub const EXCHANGE_FAILED: Refused = lasting("ChatGPT could not finish this sign-in. Start again.");
pub const INCOMPLETE: Refused = lasting("ChatGPT returned an incomplete sign-in. Start again.");
pub const UNVERIFIED: Refused = lasting(
    "ChatGPT's account details could not be verified. Nothing was changed. Start the sign-in again.",
);
pub const DIFFERENT_ACCOUNT: Refused = lasting(
    "ChatGPT returned a different account from the one OpenAlgo is signed in to. Nothing was changed. To switch accounts, disconnect ChatGPT and remove the saved account first.",
);
pub const CHANGED_DURING: Refused =
    lasting("The saved ChatGPT sign-in changed while this sign-in was in progress. Start again.");

// The network and the disk.
pub const UNREACHABLE: Refused = passing(
    "OpenAlgo could not reach ChatGPT securely. Check the internet connection and try again; the saved sign-in is kept.",
);
pub const KEYS_UNAVAILABLE: Refused = passing(
    "ChatGPT's account keys are unavailable right now. Try again later; the saved sign-in is kept.",
);
pub const SAVE_FAILED: Refused = passing("OpenAlgo could not save the ChatGPT sign-in. Try again.");
pub const READ_FAILED: Refused =
    passing("OpenAlgo could not read the saved ChatGPT sign-in. Try again.");
pub const UNEXPECTED: Refused = passing("The ChatGPT sign-in failed unexpectedly. Try again.");

// Renewing access.
pub const RENEW_LATER: Refused = passing(
    "ChatGPT could not renew access right now. Try again shortly; the saved sign-in is kept.",
);
pub const RENEW_NOT_YET: Refused =
    lasting("ChatGPT is not ready to renew access yet. Try again in a minute.");
pub const RENEW_UNVERIFIED: Refused = lasting(
    "ChatGPT's renewed sign-in could not be verified. Sign in with ChatGPT again in agent settings.",
);
pub const REGISTRATION_REFUSED: Refused = lasting(
    "ChatGPT no longer accepts OpenAlgo's registration for this sign-in. Disconnect ChatGPT, remove the saved account and sign in again.",
);
pub const RENEW_SLOW: Refused =
    passing("ChatGPT is taking too long to renew access. Try again shortly.");

// A sign-in brought from another computer.
pub const IMPORT_INVALID: Refused =
    lasting("This file is not a ChatGPT sign-in made by the OpenAlgo sign-in tool.");
pub const IMPORT_NO_PLAN: Refused = lasting(
    "This sign-in does not allow ChatGPT plan usage. Run the sign-in tool again and allow plan usage.",
);
pub const IMPORT_ENDED: Refused = lasting(
    "ChatGPT no longer accepts this sign-in, because it is too old or was ended. Nothing was changed. Run the sign-in tool again.",
);
pub const IMPORT_CHECK_LATER: Refused = passing(
    "ChatGPT could not check this sign-in right now. Nothing was changed. Get a new import code and try again shortly.",
);
pub const IMPORT_CODE_REFUSED: &str = "This import code is wrong, already used or expired. Make a new code in OpenAlgo's agent settings and enter it in the sign-in tool.";
pub const IMPORT_STORED: &str =
    "ChatGPT is connected. OpenAlgo renews access on its own from now on.";

// Signing out.
pub const REVOKED: &str = "ChatGPT is disconnected and OpenAlgo's access to your plan was revoked.";
pub const NOT_REVOKED: &str = "ChatGPT is disconnected here, but ChatGPT did not confirm that OpenAlgo's access was revoked. Remove OpenAlgo's access in ChatGPT Settings as well.";
pub const TRANSFERRED: &str = "ChatGPT is disconnected here. A sign-in transferred from another computer cannot be revoked from this server, so remove OpenAlgo's access in ChatGPT Settings as well.";
pub const NOTHING_CONNECTED: &str = "ChatGPT was not connected.";
pub const ACCOUNT_REMOVED: &str = "The saved ChatGPT account was removed from OpenAlgo.";

// The page the browser lands on.
pub const PAGE_FINISHING: &str =
    "OpenAlgo is finishing your ChatGPT sign-in. You can close this tab and return to OpenAlgo.";
pub const PAGE_DENIED: &str =
    "ChatGPT sign-in was not approved. You can close this tab and return to OpenAlgo.";
pub const PAGE_INVALID: &str = "This sign-in link is not valid or has expired. Return to OpenAlgo and start the sign-in again.";

const PLAN_SIGN_IN_AGAIN: &str =
    "Your ChatGPT sign-in is no longer valid. Sign in with ChatGPT again in agent settings.";
const PLAN_ANOTHER_MODEL: &str = "A ChatGPT plan cannot run this request. Choose a model with an API key in agent settings for it.";

/// OpenAI's error codes for plan usage and what each means to the trader
/// (the web's `_PLAN_MARKERS`).
pub(crate) const PLAN_CODES: &[(&str, &str)] = &[
    (
        "subscription_sharing_usage_limit_exceeded",
        "Your ChatGPT plan has reached its usage limit for OpenAlgo. Check Usage in ChatGPT Settings, or wait for the limit to reset.",
    ),
    (
        "subscription_sharing_usage_unavailable",
        "ChatGPT could not check your plan's usage right now. Try again in a few minutes.",
    ),
    (
        "subscription_sharing_user_not_eligible",
        "This ChatGPT account's plan cannot be used from OpenAlgo. Check the plan in ChatGPT Settings, or choose a model with an API key in agent settings.",
    ),
    (
        "subscription_sharing_unsupported_capability",
        PLAN_ANOTHER_MODEL,
    ),
    ("subscription_sharing_route_not_supported", PLAN_ANOTHER_MODEL),
    ("subscription_sharing_invalid_user", PLAN_SIGN_IN_AGAIN),
    (
        "subscription_sharing_user_unavailable",
        "ChatGPT cannot serve this account right now. Try again in a few minutes.",
    ),
    (
        "chatpass_v2_scope_not_authorized",
        "This ChatGPT sign-in does not allow plan usage. Sign in with ChatGPT again in agent settings and allow plan usage.",
    ),
    (
        "chatpass_v2_invalid_authorization_context",
        PLAN_SIGN_IN_AGAIN,
    ),
];

/// The sentence for one of OpenAI's plan usage errors, when the provider's
/// text carries its code (the web's `plan_error_sentence`).
pub fn plan_error(text: &str) -> Option<&'static str> {
    let lowered = text.to_lowercase();
    PLAN_CODES
        .iter()
        .find(|(code, _)| lowered.contains(code))
        .map(|(_, sentence)| *sentence)
}
