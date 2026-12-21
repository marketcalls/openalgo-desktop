//! Who may create the account and how it signs in, per build
//! (docs/server-build.md, W6).
//!
//! The desktop creates its account on the setup page of this computer and
//! starts fresh from its window; two-factor sign-in is the trader's choice
//! (the Profile TOTP tab). The OpenAlgo server is on the internet all day:
//!
//! - the account is created (`openalgo-server setup`) and started fresh
//!   (`openalgo-server reset`) on the server's command line only, never
//!   from a browser, so a fresh server cannot be claimed by whoever opens
//!   its page first;
//! - two-factor sign-in is required, and the authenticator is set up on
//!   the server's terminal too: `setup` and `reset` show its QR code and
//!   write nothing until a code from it is right, so the password alone
//!   never signs in or enrolls one. A sign-in to an account with no
//!   authenticator (a desktop data folder brought to the server) is
//!   refused with [`AUTHENTICATOR_ON_COMMAND_LINE`]: `setup` enrolls it.
//!
//! `openalgo-server serve` switches the server's rules on before its
//! listeners start (`use_server_rules`); every other app keeps the
//! desktop's.

use std::sync::atomic::{AtomicBool, Ordering};

/// Two-factor sign-in on the OpenAlgo server: required (the plan's default;
/// its open question 9 lets the maintainer reverse it, here and only here).
pub const SERVER_REQUIRES_TWO_FACTOR: bool = true;

/// What a browser hears where the server creates or resets the account on
/// its command line only.
/// The command named is the one that works for a native and a Docker
/// install alike (`openalgo-ctl` runs the binary as the instance's user, or
/// in its container).
pub const SETUP_ON_COMMAND_LINE: &str = "On the OpenAlgo server the account is created on the \
server, not in a browser. Connect to the server over SSH and run sudo openalgo-ctl setup (add \
the instance's name if the server runs more than one), then sign in here.";

/// What a right password hears on the server when its account has no
/// authenticator yet: no browser enrolls one (trust on first use would let
/// whoever has the password choose the second factor).
pub const AUTHENTICATOR_ON_COMMAND_LINE: &str = "Two-factor sign-in is not set up for this \
account. Connect to the server over SSH and run sudo openalgo-ctl setup (add the instance's \
name if the server runs more than one) to set it up with an authenticator app, then sign in \
here.";

/// The account rules of one running app.
#[derive(Debug)]
pub struct AccountRules {
    command_line_only: AtomicBool,
    two_factor_required: AtomicBool,
}

impl Default for AccountRules {
    /// The desktop's.
    fn default() -> Self {
        Self {
            command_line_only: AtomicBool::new(false),
            two_factor_required: AtomicBool::new(false),
        }
    }
}

impl AccountRules {
    /// Switch to the OpenAlgo server's rules.
    pub fn use_server_rules(&self) {
        self.command_line_only.store(true, Ordering::SeqCst);
        self.two_factor_required
            .store(SERVER_REQUIRES_TWO_FACTOR, Ordering::SeqCst);
    }

    /// Whether the account is created and started fresh only on the
    /// command line (`POST /setup` refused from every browser).
    pub fn account_on_command_line(&self) -> bool {
        self.command_line_only.load(Ordering::SeqCst)
    }

    /// Whether every sign-in needs an enrolled authenticator and its code.
    pub fn two_factor_required(&self) -> bool {
        self.two_factor_required.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_rules_until_the_server_switches_them_on() {
        let r = AccountRules::default();
        assert!(!r.account_on_command_line());
        assert!(!r.two_factor_required());
        r.use_server_rules();
        assert!(r.account_on_command_line());
        assert_eq!(r.two_factor_required(), SERVER_REQUIRES_TWO_FACTOR);
    }

    /// The refusal names the real command, not a placeholder program.
    #[test]
    fn the_refusal_names_the_server_command() {
        assert!(SETUP_ON_COMMAND_LINE.contains("sudo openalgo-ctl setup"));
    }
}
