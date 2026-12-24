//! The stored broker session after a password sign-in: brought back while the
//! broker accepts it, ended when the broker says it is over, and kept for the
//! next sign-in when the broker does not say (a timeout, a rate limit, an
//! outage, or an answer that names no reason; web openalgo#2682).

use super::BrokerAuthService;
use crate::brokers::catalog;
use crate::brokers::common::session_refusal;
use crate::db::sqlite::{auth, credentials};
use crate::error::{AppError, Result};
use crate::events::Event;
use crate::state::{AppState, BrokerSession};
use chrono::{DateTime, Utc};
use std::time::Duration;

const RESUME_CHECK_TIMEOUT: Duration = Duration::from_secs(15);

/// What the broker says of a stored session.
enum Standing {
    Accepted,
    /// The broker said, with a code it documents, that it has ended.
    Ended,
    /// It did not say: nothing changes.
    Unknown,
}

impl BrokerAuthService {
    /// Resume the stored session after a password sign-in. `Ok(None)` when
    /// there is nothing to resume or the broker does not accept it; one it
    /// says has ended is revoked.
    pub async fn try_resume(state: &AppState) -> Result<Option<BrokerSession>> {
        if let Some(s) = state.get_broker_session() {
            return Ok(Some(s));
        }
        // A session the trader ended whose row could not be revoked yet is
        // never brought back: the pending revoke is written first, and
        // while it cannot be, nothing is resumed. Once written, only what
        // it spared can come back (a crypto session the boundary kept).
        if Self::revoke_is_pending(state) {
            if let Err(e) = Self::retry_pending_revoke(state) {
                tracing::warn!("The ended broker session is still to be revoked: {}", e);
                return Ok(None);
            }
        }
        let Some(stored) = Self::resumable_stored_session(state)? else {
            return Ok(None);
        };
        match Self::ask_broker(state, &stored).await? {
            Standing::Accepted => Self::install_resumed(state, stored).await,
            Standing::Ended => {
                Self::revoke_ended(state, &stored).await?;
                Ok(None)
            }
            Standing::Unknown => Ok(None),
        }
    }

    /// The latest stored session, if it may still be resumed. One from
    /// before the daily boundary is revoked instead; a continuous (crypto)
    /// session has no daily boundary (SES-01), and the broker checks its
    /// token either way.
    fn resumable_stored_session(state: &AppState) -> Result<Option<auth::StoredBrokerSession>> {
        let stored = {
            let conn = state.sqlite.conn()?;
            match auth::latest_active(&conn, &state.security) {
                Ok(s) => s,
                Err(AppError::Locked) => None,
                Err(e) => return Err(e),
            }
        };
        let Some(stored) = stored else {
            return Ok(None);
        };
        let cfg = state.server_config();
        if catalog::has_daily_boundary(&stored.broker_id)
            && !crate::session::boundary::is_fresh(
                stored.authenticated_at,
                state.now(),
                cfg.session_expiry_hour,
                cfg.session_expiry_minute,
            )
        {
            let conn = state.sqlite.conn()?;
            auth::revoke(&conn, &stored.broker_id)?;
            return Ok(None);
        }
        Ok(Some(stored))
    }

    /// Whether the broker still accepts the stored token. Like the web, a
    /// cheap funds call proves it; per-login state the token does not carry
    /// (Kotak's UCC) comes back from the stored broker credentials first.
    /// The token is checked with the account it was stored with, as the
    /// resumed session will use it (Pocketful's calls all name it).
    async fn ask_broker(state: &AppState, stored: &auth::StoredBrokerSession) -> Result<Standing> {
        let Some(broker) = state.brokers.get(&stored.broker_id) else {
            return Ok(Standing::Unknown);
        };
        let stored_creds = {
            let conn = state.sqlite.conn()?;
            credentials::load(&conn, &state.security, &stored.broker_id)?
        };
        if let Some(c) = &stored_creds {
            broker.restore_session(&Self::stored_input(c));
        }
        let mut token = crate::brokers::types::AuthToken::new(stored.auth_token.expose());
        if let Some(user_id) = stored.user_id.as_deref().filter(|u| !u.is_empty()) {
            token = token.with_user_id(user_id);
        }
        let check = session_refusal::watching(broker.get_funds(&token));
        Ok(
            match tokio::time::timeout(RESUME_CHECK_TIMEOUT, check).await {
                Ok((Ok(_), _)) => Standing::Accepted,
                Ok((Err(e), refused)) => {
                    tracing::info!(
                        refused,
                        "Stored broker session not accepted by broker: {}",
                        e.code()
                    );
                    if refused {
                        Standing::Ended
                    } else {
                        Standing::Unknown
                    }
                }
                Err(_) => {
                    tracing::info!("Broker did not answer the session check in time");
                    Standing::Unknown
                }
            },
        )
    }

    /// Revoke a stored session the broker said has ended, so it is not asked
    /// about again and its token does not stay in the database (web
    /// `_revoke_dead_session`). Under the session lock, and only while it is
    /// still the one stored: a sign-in that finished during the check is
    /// never revoked by it.
    async fn revoke_ended(state: &AppState, ended: &auth::StoredBrokerSession) -> Result<()> {
        let _held = Self::session_lock(state).await;
        if state.get_broker_session().is_some() {
            return Ok(());
        }
        let conn = state.sqlite.conn()?;
        if Self::still_stored(state, &conn, &ended.broker_id, ended.authenticated_at)? {
            auth::revoke(&conn, &ended.broker_id)?;
            tracing::info!("Revoked the ended {} session", ended.broker_id);
        }
        Ok(())
    }

    /// Whether the session checked is still the latest one stored.
    fn still_stored(
        state: &AppState,
        conn: &rusqlite::Connection,
        broker_id: &str,
        authenticated_at: DateTime<Utc>,
    ) -> Result<bool> {
        Ok(auth::latest_active(conn, &state.security)?
            .is_some_and(|s| s.broker_id == broker_id && s.authenticated_at == authenticated_at))
    }

    /// Install the resumed session. A sign-in or a sign-out may have
    /// finished during the broker's check: under the session lock, the
    /// stored session comes back only if nothing changed meanwhile.
    async fn install_resumed(
        state: &AppState,
        stored: auth::StoredBrokerSession,
    ) -> Result<Option<BrokerSession>> {
        let session = BrokerSession {
            broker_id: stored.broker_id,
            auth_token: stored.auth_token,
            feed_token: stored.feed_token,
            user_id: stored.user_id.unwrap_or_default(),
            user_name: stored.user_name,
            authenticated_at: stored.authenticated_at,
        };
        let _held = Self::session_lock(state).await;
        if let Some(s) = state.get_broker_session() {
            return Ok(Some(s));
        }
        if Self::revoke_is_pending(state) {
            return Ok(None);
        }
        let still_stored = {
            let conn = state.sqlite.conn()?;
            Self::still_stored(state, &conn, &session.broker_id, session.authenticated_at)?
        };
        if !still_stored {
            return Ok(None);
        }
        state.set_broker_session(Some(session.clone()));
        state.bus.publish(Event::BrokerConnected {
            broker: session.broker_id.clone(),
            user_id: Some(session.user_id.clone()),
        });
        tracing::info!("Resumed broker session for {}", session.broker_id);
        Self::activate(state, &session).await;
        Ok(Some(session))
    }
}
