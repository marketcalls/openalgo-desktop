//! Browser sessions for the UI (the Flask session equivalent).
//!
//! The cookie carries only a random 256-bit id (HttpOnly, SameSite=Lax,
//! Path=/). Everything else stays in this in-memory store, which is bounded:
//! unauthenticated sessions expire after 30 idle minutes, the store never
//! holds more than `MAX_SESSIONS`, and every session is dropped at the daily
//! boundary like the web's permanent-session expiry.

use base64::Engine;
use chrono::{DateTime, Duration, Utc};
use held::Sessions;
use rand::RngCore;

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

/// The sessions behind their lock, and who is told when one ends.
mod held {
    use super::{random_token, WebSession};
    use chrono::{DateTime, Utc};
    use parking_lot::Mutex;
    use std::collections::HashMap;
    use std::sync::OnceLock;

    type Map = HashMap<String, WebSession>;
    type OnEnded = Box<dyn Fn(&[String]) + Send + Sync>;

    /// The browsers' sessions, and the app's own.
    struct Held {
        map: Map,
        /// The id of the app's own session ([`Sessions::own`]).
        own: String,
    }

    /// An id for the app's own session. No browser's is like it: a
    /// [`random_token`] has no colon.
    fn own_id() -> String {
        format!("app:{}", random_token())
    }

    fn any_signed_in(map: &Map) -> bool {
        map.values().any(|s| s.user.is_some())
    }

    /// The only way to write the sessions is [`Sessions::change`], which
    /// sees every signed-in session that ends, whatever ended it: a new way
    /// to end one cannot forget to say so.
    pub(super) struct Sessions {
        held: Mutex<Held>,
        /// Moves after a signed-in session ended.
        pub(super) ended: tokio::sync::watch::Sender<u64>,
        on_ended: OnceLock<OnEnded>,
    }

    impl Default for Sessions {
        fn default() -> Self {
            Self {
                held: Mutex::new(Held {
                    map: Map::new(),
                    own: own_id(),
                }),
                ended: tokio::sync::watch::channel(0).0,
                on_ended: OnceLock::new(),
            }
        }
    }

    impl Sessions {
        /// Who ends what a session started; set once, as the app is built.
        pub(super) fn on_ended(&self, tell: OnEnded) {
            if self.on_ended.set(tell).is_err() {
                tracing::error!("The end of a session already has its listener");
            }
        }

        pub(super) fn read<R>(&self, f: impl FnOnce(&Map) -> R) -> R {
            f(&self.held.lock().map)
        }

        /// The app's own session and whose it is, while a browser is signed
        /// in since `boundary`.
        pub(super) fn own(&self, boundary: DateTime<Utc>) -> Option<(String, String)> {
            let held = self.held.lock();
            let current = |s: &&WebSession| s.since(boundary);
            let user = held
                .map
                .values()
                .filter(current)
                .find_map(|s| s.user.clone())?;
            Some((held.own.clone(), user))
        }

        /// Write the sessions, then tell who listens which signed-in ones
        /// ended, before the caller goes on and without the lock. With the
        /// last of them the app's own ends; its next one has another id.
        pub(super) fn change<R>(&self, f: impl FnOnce(&mut Map) -> R) -> R {
            let (answer, ended) = {
                let mut held = self.held.lock();
                let mut ended: Vec<String> = held
                    .map
                    .values()
                    .filter(|s| s.user.is_some())
                    .map(|s| s.id.clone())
                    .collect();
                let answer = f(&mut held.map);
                let map = &held.map;
                ended.retain(|id| map.get(id).is_none_or(|s| s.user.is_none()));
                if !ended.is_empty() && !any_signed_in(map) {
                    ended.push(std::mem::replace(&mut held.own, own_id()));
                }
                (answer, ended)
            };
            if !ended.is_empty() {
                if let Some(tell) = self.on_ended.get() {
                    tell(&ended);
                }
                self.ended.send_modify(|g| *g = g.wrapping_add(1));
            }
            answer
        }
    }
}

#[derive(Default)]
pub struct WebSessionStore {
    sessions: Sessions,
    /// Why a broker sign-in that came back to Select Broker failed, read
    /// once by the session it belongs to; cleared with the sessions.
    pub(crate) sign_in_failures: super::sign_in_failures::SignInFailures,
}

impl WebSessionStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Changes after a signed-in session ended (sign-out, password change
    /// or reset, account reset, the daily boundary, id rotation, eviction),
    /// so live update connections of ended sessions are closed (security
    /// review S-09).
    pub fn subscribe_ended(&self) -> tokio::sync::watch::Receiver<u64> {
        self.sessions.ended.subscribe()
    }

    /// `tell` hears the ids of the signed-in sessions that end, each time
    /// and from whatever ends them, before the call that ended them returns.
    /// It must not use this store.
    pub fn on_ended(&self, tell: impl Fn(&[String]) + Send + Sync + 'static) {
        self.sessions.on_ended(Box::new(tell));
    }

    /// The app's own session and its user: what the app starts itself runs
    /// in it ([`crate::session::of_the_app`]). There is one while a browser
    /// is signed in since `boundary`; it ends with the last of them, and the
    /// one after it has another id. It is no browser's: a cookie that names
    /// it is signed out, for it is not among the sessions.
    pub fn of_the_app(&self, boundary: DateTime<Utc>) -> Option<(String, String)> {
        self.sessions.own(boundary)
    }

    /// Whether session `id` is signed in, and has been since `boundary`.
    /// A read: it ends nothing and does not count as use.
    pub fn is_signed_in(&self, id: &str, boundary: DateTime<Utc>) -> bool {
        self.sessions.read(|map| {
            map.get(id)
                .is_some_and(|s| s.user.is_some() && s.since(boundary))
        })
    }

    fn expired(s: &WebSession, now: DateTime<Utc>) -> bool {
        s.user.is_none()
            && s.last_seen
                .map(|t| now - t > Duration::seconds(ANON_IDLE))
                .unwrap_or(true)
    }

    pub fn create(&self, now: DateTime<Utc>) -> WebSession {
        let s = WebSession {
            id: random_token(),
            csrf_token: random_token(),
            created_at: Some(now),
            last_seen: Some(now),
            ..Default::default()
        };
        self.sessions.change(|map| {
            if map.len() >= MAX_SESSIONS {
                map.retain(|_, s| !Self::expired(s, now));
            }
            while map.len() >= MAX_SESSIONS {
                // Evict the least recently seen, preferring anonymous sessions
                // that hold no sign-in waiting for its code: a flood of new
                // sessions (each cookie-less `/auth/csrf-token` makes one) must
                // not drop the trader's sign-in between the password and the
                // code. Only the right password makes such a session.
                let victim = map
                    .values()
                    .min_by_key(|s| (s.user.is_some(), s.pending_totp_user.is_some(), s.last_seen))
                    .map(|s| s.id.clone());
                match victim {
                    Some(v) => map.remove(&v),
                    None => break,
                };
            }
            map.insert(s.id.clone(), s.clone());
        });
        s
    }

    pub fn get(&self, id: &str, now: DateTime<Utc>) -> Option<WebSession> {
        self.sessions.change(|map| {
            let expired = map.get(id).map(|s| Self::expired(s, now))?;
            if expired {
                map.remove(id);
                return None;
            }
            let s = map.get_mut(id)?;
            s.last_seen = Some(now);
            Some(s.clone())
        })
    }

    pub fn update<F: FnOnce(&mut WebSession)>(&self, id: &str, f: F) -> bool {
        self.sessions.change(|map| match map.get_mut(id) {
            Some(s) => {
                f(s);
                true
            }
            None => false,
        })
    }

    /// Replace the session id (fixation hygiene on sign-in) keeping nothing
    /// from the old session but the CSRF token.
    pub fn rotate(&self, old_id: &str, now: DateTime<Utc>) -> WebSession {
        let old = self.sessions.change(|map| map.remove(old_id));
        let csrf = old.map(|s| s.csrf_token);
        let mut s = self.create(now);
        if let Some(c) = csrf {
            s.csrf_token = c;
            self.update(&s.id, |x| x.csrf_token = s.csrf_token.clone());
        }
        s
    }

    pub fn remove(&self, id: &str) {
        self.sessions.change(|map| map.remove(id));
    }

    /// Forget every session's waiting two-factor enrollment, when
    /// two-factor sign-in is turned on or off: a secret drawn before that
    /// is never confirmed after it (`services::two_factor_service`).
    pub fn forget_pending_authenticators(&self) {
        self.sessions.change(|map| {
            for s in map.values_mut() {
                s.pending_authenticator = None;
            }
        });
    }

    /// Drop every session (logout means all devices; daily boundary;
    /// password change).
    pub fn clear(&self) {
        self.sessions.change(|map| map.clear());
        self.sign_in_failures.clear();
    }

    /// End the sessions signed in (or, anonymous, created) before
    /// `boundary` (the daily boundary, SES-02); a session from after it
    /// stays. Returns how many ended.
    pub fn end_before(&self, boundary: DateTime<Utc>) -> usize {
        self.sessions.change(|map| {
            let before = map.len();
            map.retain(|_, s| s.since(boundary));
            before - map.len()
        })
    }

    /// End the signed-in sessions beyond [`MAX_SIGNED_IN`], those signed
    /// in longest ago first, never `keep` (the sign-in that just
    /// completed). Returns how many ended.
    pub fn cap_signed_in(&self, keep: &str) -> usize {
        self.sessions.change(|map| {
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
        })
    }

    pub fn len(&self) -> usize {
        self.sessions.read(|map| map.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The signed-in user, if any session has one (single-user app).
    pub fn signed_in_user(&self) -> Option<String> {
        self.sessions
            .read(|map| map.values().find_map(|s| s.user.clone()))
    }

    /// Signed-in sessions (security dashboard), most recently seen first.
    pub fn authenticated_sessions(&self) -> Vec<WebSession> {
        let mut v: Vec<WebSession> = self
            .sessions
            .read(|map| map.values().filter(|s| s.user.is_some()).cloned().collect());
        v.sort_by_key(|a| std::cmp::Reverse(a.last_seen));
        v
    }

    pub fn authenticated_count(&self) -> usize {
        self.sessions
            .read(|map| map.values().filter(|s| s.user.is_some()).count())
    }

    /// Forget every sign-in that has waited for its authenticator code past
    /// `PENDING_TOTP_SECS`, and the keys its password opened with it, even
    /// when its browser never comes back (KEY-01: staged keys do not linger
    /// in memory). The session poll runs it every 30 seconds. Returns how
    /// many were forgotten.
    pub fn drop_stale_sign_ins(&self, now: DateTime<Utc>) -> usize {
        self.sessions.change(|map| {
            let mut n = 0;
            for s in map.values_mut() {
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
        })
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

    /// What the app starts itself ends with the last signed-in browser, and
    /// not with one of several. A cookie that names the app's session opens
    /// nothing.
    #[test]
    fn the_apps_own_session_lasts_while_a_browser_is_signed_in() {
        use std::sync::{Arc, Mutex};
        let st = WebSessionStore::new();
        let told = Arc::new(Mutex::new(Vec::<String>::new()));
        let hears = told.clone();
        st.on_ended(move |ids| hears.lock().unwrap().extend_from_slice(ids));
        let now = Utc::now();
        let morning = now - Duration::hours(1);
        let sign_in = |at: DateTime<Utc>| {
            let s = st.create(at);
            st.update(&s.id, |x| {
                x.user = Some("trader".into());
                x.authenticated_at = Some(at);
            });
            s.id
        };
        st.create(now);
        assert_eq!(st.of_the_app(morning), None, "nobody is signed in");
        let (one, two) = (sign_in(now), sign_in(now));
        let (own, user) = st.of_the_app(morning).expect("somebody is");
        assert_eq!(user, "trader");
        assert!(st.get(&own, now).is_none(), "no browser has it");
        assert_eq!(
            st.of_the_app(now + Duration::seconds(1)),
            None,
            "a sign-in of the day before"
        );
        st.remove(&one);
        assert_eq!(st.of_the_app(morning), Some((own.clone(), user)));
        assert_eq!(*told.lock().unwrap(), [one]);
        st.remove(&two);
        assert_eq!(st.of_the_app(morning), None);
        assert_eq!(told.lock().unwrap()[1..], [two, own.clone()]);
        sign_in(now);
        assert_ne!(st.of_the_app(morning).expect("signed in again").0, own);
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
            st.sessions.read(|map| map.contains_key(&waiting.id)),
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
        let s = st
            .sessions
            .read(|map| map.get(&waiting.id).cloned())
            .unwrap();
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

    /// Every way a signed-in session ends tells who listens, with its id
    /// and nothing else: what the session started ends with it.
    #[test]
    fn whatever_ends_a_signed_in_session_says_so() {
        type End = fn(&WebSessionStore, &str, DateTime<Utc>);
        let ends: [(&str, End); 8] = [
            ("remove", |st, id, _| st.remove(id)),
            ("clear", |st, _, _| st.clear()),
            ("rotate", |st, id, now| {
                st.rotate(id, now);
            }),
            ("the daily boundary", |st, _, now| {
                st.end_before(now + Duration::seconds(1));
            }),
            ("a sixth sign-in", |st, _, now| {
                for _ in 0..MAX_SIGNED_IN {
                    let s = st.create(now + Duration::seconds(1));
                    st.update(&s.id, |x| {
                        x.user = Some("u".into());
                        x.authenticated_at = Some(now + Duration::seconds(1));
                    });
                    st.cap_signed_in(&s.id);
                }
            }),
            ("eviction", |st, _, now| {
                for _ in 0..MAX_SESSIONS {
                    let s = st.create(now + Duration::seconds(1));
                    st.update(&s.id, |x| x.user = Some("u".into()));
                }
            }),
            ("a sign-out in place", |st, id, _| {
                st.update(id, |x| x.user = None);
            }),
            ("a stale session read as signed out", |st, id, now| {
                st.update(id, |x| x.user = None);
                st.get(id, now + Duration::seconds(ANON_IDLE + 1));
            }),
        ];
        for (how, end) in ends {
            let st = WebSessionStore::new();
            let now = Utc::now();
            let told = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
            let heard = told.clone();
            st.on_ended(move |ids| heard.lock().extend_from_slice(ids));
            let anonymous = st.create(now + Duration::seconds(2));
            let s = st.create(now);
            st.update(&s.id, |x| {
                x.user = Some("u".into());
                x.authenticated_at = Some(now);
            });
            assert!(st.is_signed_in(&s.id, now), "{}", how);
            assert!(!st.is_signed_in(&s.id, now + Duration::seconds(1)));
            let (own, _) = st.of_the_app(now).unwrap();
            let mut signal = st.subscribe_ended();
            signal.borrow_and_update();
            st.remove(&anonymous.id);
            assert!(told.lock().is_empty(), "{}: nobody was signed in", how);
            end(&st, &s.id, now);
            // The app's own ends with the last browser's, and only then.
            let mut ended = vec![s.id.clone()];
            if st.authenticated_count() == 0 {
                ended.push(own);
            }
            assert_eq!(*told.lock(), ended, "{}", how);
            assert!(signal.has_changed().unwrap(), "{}", how);
            assert!(!st.is_signed_in(&s.id, now), "{}", how);
        }
    }
}
