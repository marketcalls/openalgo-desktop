//! Browser sessions for the UI (the Flask session equivalent).
//!
//! The cookie carries only a random 256-bit id (HttpOnly, SameSite=Lax,
//! Path=/). Everything else stays in this in-memory store, which is bounded:
//! unauthenticated sessions expire after 30 idle minutes, the store never
//! holds more than `MAX_SESSIONS`, and every session is dropped at the daily
//! boundary like the web's permanent-session expiry.

use base64::Engine;
use chrono::{DateTime, Duration, Utc};
use parking_lot::Mutex;
use rand::RngCore;
use std::collections::HashMap;

pub const COOKIE_NAME: &str = "session";
pub const MAX_SESSIONS: usize = 256;
pub const ANON_IDLE: i64 = 30 * 60;
pub const PENDING_TOTP_SECS: i64 = 300;
/// Signed-in sessions kept at once (web `MAX_SESSIONS_PER_USER`): a sixth
/// sign-in ends the one signed in longest ago, so Active Sessions lists
/// every device that can act on the account (web login eval
/// `sessions-capped-at-five`).
pub const MAX_SIGNED_IN: usize = 5;

#[derive(Clone, Default)]
pub struct WebSession {
    pub id: String,
    pub user: Option<String>,
    pub csrf_token: String,
    pub created_at: Option<DateTime<Utc>>,
    pub last_seen: Option<DateTime<Utc>>,
    pub authenticated_at: Option<DateTime<Utc>>,
    pub pending_totp_user: Option<String>,
    pub pending_totp_started: Option<DateTime<Utc>>,
    /// The credentials generation read at the password step of a sign-in
    /// waiting for its code (`SecurityManager::credentials_epoch`).
    pub pending_epoch: Option<u64>,
    pub totp_verified_at: Option<DateTime<Utc>>,
    /// When this session's password was last checked: by the sign-in that
    /// completed it (not the password step of a two-factor sign-in) or by
    /// the device approval page's "Confirm your password". Device approvals
    /// need it within ten minutes (`device_auth::service::freshness`).
    pub password_verified_at: Option<DateTime<Utc>>,
    /// The keys a sign-in's password opened while it waits for the
    /// authenticator code: used only to check the code, installed only with
    /// the signed-in session, dropped (and zeroed) when this session ends
    /// (KEY-01).
    pub pending_keys: Option<crate::security::Unlocked>,
    /// A new authenticator this signed-in session was shown after proving
    /// the password again, waiting for a code from the app before it
    /// counts (`services::two_factor_service`, the server's Profile).
    /// Never shown twice and never stored until proven.
    pub pending_authenticator: Option<PendingAuthenticator>,
}

/// An authenticator enrollment waiting for its first code.
#[derive(Clone)]
pub struct PendingAuthenticator {
    pub secret: crate::security::Secret,
    pub started: DateTime<Utc>,
}

impl std::fmt::Debug for WebSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebSession")
            .field("user", &self.user)
            .field("authenticated_at", &self.authenticated_at)
            .finish_non_exhaustive()
    }
}

impl WebSession {
    /// Whether it was signed in (or, anonymous, created) at or after
    /// `boundary`: what a daily boundary keeps (SES-02).
    pub fn since(&self, boundary: DateTime<Utc>) -> bool {
        self.authenticated_at
            .or(self.created_at)
            .is_some_and(|t| t >= boundary)
    }

    /// Forget a sign-in waiting for its authenticator code, and the keys
    /// its password opened (KEY-01: they leave memory with it).
    pub fn forget_pending_sign_in(&mut self) {
        self.pending_totp_user = None;
        self.pending_totp_started = None;
        self.pending_epoch = None;
        self.pending_keys = None;
    }
}

pub fn random_token() -> String {
    let mut b = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut b);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

pub struct WebSessionStore {
    map: Mutex<HashMap<String, WebSession>>,
    /// Bumped after any session ends (sign-out, password change or reset,
    /// account reset, the daily boundary, id rotation, eviction), so live
    /// update connections of ended sessions are closed (security review
    /// S-09).
    ended: tokio::sync::watch::Sender<u64>,
    /// Why a broker sign-in that came back to Select Broker failed, read
    /// once by the session it belongs to; cleared with the sessions.
    pub(crate) sign_in_failures: super::sign_in_failures::SignInFailures,
}

impl Default for WebSessionStore {
    fn default() -> Self {
        Self {
            map: Mutex::new(HashMap::new()),
            ended: tokio::sync::watch::channel(0).0,
            sign_in_failures: Default::default(),
        }
    }
}

impl WebSessionStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Changes after any session ended.
    pub fn subscribe_ended(&self) -> tokio::sync::watch::Receiver<u64> {
        self.ended.subscribe()
    }

    fn signal_ended(&self) {
        self.ended.send_modify(|g| *g = g.wrapping_add(1));
    }

    fn expired(s: &WebSession, now: DateTime<Utc>) -> bool {
        s.user.is_none()
            && s.last_seen
                .map(|t| now - t > Duration::seconds(ANON_IDLE))
                .unwrap_or(true)
    }

    pub fn create(&self, now: DateTime<Utc>) -> WebSession {
        let mut map = self.map.lock();
        if map.len() >= MAX_SESSIONS {
            map.retain(|_, s| !Self::expired(s, now));
        }
        let mut evicted_signed_in = false;
        while map.len() >= MAX_SESSIONS {
            // Evict the least recently seen, preferring anonymous sessions
            // that hold no sign-in waiting for its code: a flood of new
            // sessions (each cookie-less `/auth/csrf-token` makes one) must
            // not drop the trader's sign-in between the password and the
            // code. Only the right password makes such a session.
            let victim = map
                .values()
                .min_by_key(|s| (s.user.is_some(), s.pending_totp_user.is_some(), s.last_seen))
                .map(|s| (s.id.clone(), s.user.is_some()));
            match victim {
                Some((v, signed_in)) => {
                    map.remove(&v);
                    evicted_signed_in |= signed_in;
                }
                None => break,
            }
        }
        let s = WebSession {
            id: random_token(),
            csrf_token: random_token(),
            created_at: Some(now),
            last_seen: Some(now),
            ..Default::default()
        };
        map.insert(s.id.clone(), s.clone());
        drop(map);
        if evicted_signed_in {
            self.signal_ended();
        }
        s
    }

    pub fn get(&self, id: &str, now: DateTime<Utc>) -> Option<WebSession> {
        let mut map = self.map.lock();
        let expired = map.get(id).map(|s| Self::expired(s, now))?;
        if expired {
            map.remove(id);
            return None;
        }
        let s = map.get_mut(id)?;
        s.last_seen = Some(now);
        Some(s.clone())
    }

    pub fn update<F: FnOnce(&mut WebSession)>(&self, id: &str, f: F) -> bool {
        match self.map.lock().get_mut(id) {
            Some(s) => {
                f(s);
                true
            }
            None => false,
        }
    }

    /// Replace the session id (fixation hygiene on sign-in) keeping nothing
    /// from the old session but the CSRF token.
    pub fn rotate(&self, old_id: &str, now: DateTime<Utc>) -> WebSession {
        let old = self.map.lock().remove(old_id);
        if old.is_some() {
            self.signal_ended();
        }
        let csrf = old.map(|s| s.csrf_token);
        let mut s = self.create(now);
        if let Some(c) = csrf {
            s.csrf_token = c;
            self.update(&s.id, |x| x.csrf_token = s.csrf_token.clone());
        }
        s
    }

    pub fn remove(&self, id: &str) {
        let removed = self.map.lock().remove(id).is_some();
        if removed {
            self.signal_ended();
        }
    }

    /// Forget every session's waiting two-factor enrollment, when
    /// two-factor sign-in is turned on or off: a secret drawn before that
    /// is never confirmed after it (`services::two_factor_service`).
    pub fn forget_pending_authenticators(&self) {
        for s in self.map.lock().values_mut() {
            s.pending_authenticator = None;
        }
    }

    /// Drop every session (logout means all devices; daily boundary;
    /// password change).
    pub fn clear(&self) {
        self.map.lock().clear();
        self.sign_in_failures.clear();
        self.signal_ended();
    }

    /// End the sessions signed in (or, anonymous, created) before
    /// `boundary` (the daily boundary, SES-02); a session from after it
    /// stays. Returns how many ended.
    pub fn end_before(&self, boundary: DateTime<Utc>) -> usize {
        let n = {
            let mut map = self.map.lock();
            let before = map.len();
            map.retain(|_, s| s.since(boundary));
            before - map.len()
        };
        if n > 0 {
            self.signal_ended();
        }
        n
    }

    /// End the signed-in sessions beyond [`MAX_SIGNED_IN`], those signed
    /// in longest ago first, never `keep` (the sign-in that just
    /// completed). Returns how many ended.
    pub fn cap_signed_in(&self, keep: &str) -> usize {
        let ended = {
            let mut map = self.map.lock();
            let mut others: Vec<(Option<DateTime<Utc>>, String)> = map
                .values()
                .filter(|s| s.user.is_some() && s.id != keep)
                .map(|s| (s.authenticated_at, s.id.clone()))
                .collect();
            others.sort();
            let over = (others.len() + 1).saturating_sub(MAX_SIGNED_IN);
            for (_, id) in others.iter().take(over) {
                map.remove(id);
            }
            over
        };
        if ended > 0 {
            self.signal_ended();
        }
        ended
    }

    pub fn len(&self) -> usize {
        self.map.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The signed-in user, if any session has one (single-user app).
    pub fn signed_in_user(&self) -> Option<String> {
        self.map.lock().values().find_map(|s| s.user.clone())
    }

    /// Signed-in sessions (security dashboard), most recently seen first.
    pub fn authenticated_sessions(&self) -> Vec<WebSession> {
        let mut v: Vec<WebSession> = self
            .map
            .lock()
            .values()
            .filter(|s| s.user.is_some())
            .cloned()
            .collect();
        v.sort_by_key(|a| std::cmp::Reverse(a.last_seen));
        v
    }

    pub fn authenticated_count(&self) -> usize {
        self.map
            .lock()
            .values()
            .filter(|s| s.user.is_some())
            .count()
    }

    /// Forget every sign-in that has waited for its authenticator code past
    /// `PENDING_TOTP_SECS`, and the keys its password opened with it, even
    /// when its browser never comes back (KEY-01: staged keys do not linger
    /// in memory). The session poll runs it every 30 seconds. Returns how
    /// many were forgotten.
    pub fn drop_stale_sign_ins(&self, now: DateTime<Utc>) -> usize {
        let mut n = 0;
        for s in self.map.lock().values_mut() {
            let stale = s
                .pending_totp_started
                .map(|t| now - t > Duration::seconds(PENDING_TOTP_SECS))
                .unwrap_or(true);
            if s.pending_keys.is_some() && stale {
                s.forget_pending_sign_in();
                n += 1;
            }
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_get_update_remove() {
        let st = WebSessionStore::new();
        let now = Utc::now();
        let s = st.create(now);
        assert_eq!(s.id.len(), 43);
        assert!(st.get(&s.id, now).is_some());
        st.update(&s.id, |x| x.user = Some("u".into()));
        assert_eq!(st.signed_in_user().as_deref(), Some("u"));
        st.remove(&s.id);
        assert!(st.get(&s.id, now).is_none());
    }

    #[test]
    fn anonymous_sessions_expire_and_store_is_bounded() {
        let st = WebSessionStore::new();
        let now = Utc::now();
        let a = st.create(now);
        assert!(st
            .get(&a.id, now + Duration::seconds(ANON_IDLE + 1))
            .is_none());
        let signed = st.create(now);
        st.update(&signed.id, |x| x.user = Some("u".into()));
        // A sign-in waiting for its code, older than every session the
        // flood makes (security review 2026-12-20).
        let waiting = st.create(now);
        st.update(&waiting.id, |x| x.pending_totp_user = Some("u".into()));
        for i in 0..(MAX_SESSIONS * 3) {
            st.create(now + Duration::seconds(i as i64));
        }
        assert!(st.len() <= MAX_SESSIONS);
        assert!(st.get(&signed.id, now).is_some(), "signed-in session kept");
        assert!(
            st.map.lock().contains_key(&waiting.id),
            "the sign-in waiting for its code kept"
        );
    }

    /// KEY-01: the keys a sign-in waiting for its code holds leave memory
    /// once it has waited too long, without the browser coming back.
    #[test]
    fn an_abandoned_code_step_lets_its_keys_go() {
        let st = WebSessionStore::new();
        let now = Utc::now();
        let keys = crate::security::Unlocked::random().unwrap();
        let waiting = st.create(now);
        st.update(&waiting.id, |x| {
            x.pending_totp_user = Some("u".into());
            x.pending_totp_started = Some(now);
            x.pending_epoch = Some(1);
            x.pending_keys = Some(keys.clone());
        });
        assert_eq!(st.drop_stale_sign_ins(now + Duration::seconds(60)), 0);
        assert_eq!(
            st.drop_stale_sign_ins(now + Duration::seconds(PENDING_TOTP_SECS + 1)),
            1
        );
        let s = st.map.lock().get(&waiting.id).cloned().unwrap();
        assert!(s.pending_keys.is_none() && s.pending_totp_user.is_none());
        assert!(s.pending_epoch.is_none());
    }

    #[test]
    fn rotate_changes_id_and_keeps_csrf() {
        let st = WebSessionStore::new();
        let now = Utc::now();
        let a = st.create(now);
        let b = st.rotate(&a.id, now);
        assert_ne!(a.id, b.id);
        assert_eq!(a.csrf_token, st.get(&b.id, now).unwrap().csrf_token);
        assert!(st.get(&a.id, now).is_none());
    }
}
