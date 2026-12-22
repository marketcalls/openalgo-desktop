//! Who may create the account and how its second factor is set up, per
//! build (docs/server-build.md, W6).
//!
//! The desktop creates its account on the setup page of this computer and
//! starts fresh from its window; two-factor sign-in is the trader's choice
//! (the Profile TOTP tab, with the seed stored at setup). The OpenAlgo
//! server is on the internet all day:
//!
//! - the account is created in the browser as on the web: while none
//!   exists, whoever opens the site first fills in the setup form
//!   (maintainer, 2026-12-22: "cant we have the setup like openalgo web").
//!   An instance that asks for its one-time setup link (installed with
//!   `--setup-link`, or after `openalgo-ctl setup-link`) takes the form
//!   only with that link (`services::setup_link`). The account can also be
//!   created on the server's command line (`openalgo-server setup`); it is
//!   started fresh (`openalgo-server reset`) on the command line only;
//! - two-factor sign-in is off until the trader turns it on, as on the web
//!   and the desktop (maintainer, 2026-12-21), but its seed is shown only
//!   to a request that proves the password again, always a new one, and it
//!   counts only once a code from the app proves it
//!   (`services::two_factor_service`); turning it off needs the password
//!   and a code. A signed-in session alone never reads or replaces the
//!   second factor (security audit 2026-12-21, M3).
//!
//! `openalgo-server serve` switches the server's rules on before its
//! listeners start (`use_server_rules`); every other app keeps the
//! desktop's.

use std::sync::atomic::{AtomicBool, Ordering};

/// What a browser hears from an instance that asks for its setup link,
/// when the link is missing.
pub const SETUP_NEEDS_LINK: &str = "Open the setup link the installer printed to create your \
OpenAlgo account. If you no longer have it, connect to the server over SSH and run sudo \
openalgo-ctl setup-link (add the instance's name if the server runs more than one) for a new one.";

/// The account rules of one running app.
#[derive(Debug, Default)]
pub struct AccountRules {
    /// The OpenAlgo server's rules; the desktop's when false.
    server: AtomicBool,
}

impl AccountRules {
    /// Switch to the OpenAlgo server's rules.
    pub fn use_server_rules(&self) {
        self.server.store(true, Ordering::SeqCst);
    }

    /// Whether a browser at any address may create the account while none
    /// exists (with the instance's setup link when it asks for one), and
    /// nothing starts it fresh over HTTP. The desktop takes the setup form
    /// from this computer only.
    pub fn setup_from_any_browser(&self) -> bool {
        self.server.load(Ordering::SeqCst)
    }

    /// Whether the authenticator's seed is shown only to a request that
    /// proves the password again, new for every enrollment, and two-factor
    /// sign-in goes off only with the password and a code.
    pub fn authenticator_behind_password(&self) -> bool {
        self.server.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_rules_until_the_server_switches_them_on() {
        let r = AccountRules::default();
        assert!(!r.setup_from_any_browser());
        assert!(!r.authenticator_behind_password());
        r.use_server_rules();
        assert!(r.setup_from_any_browser());
        assert!(r.authenticator_behind_password());
    }

    /// The refusal names the real command, not a placeholder program.
    #[test]
    fn the_refusal_names_the_server_command() {
        assert!(SETUP_NEEDS_LINK.contains("sudo openalgo-ctl setup-link"));
    }
}
