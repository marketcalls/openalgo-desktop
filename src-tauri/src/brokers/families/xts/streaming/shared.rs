//! The feed side of one market-data session per key (RMoney,
//! `XtsHooks::one_market_session`, web `rmoney_websocket.py` #2849).
//!
//! RMoney cancels a market-data token at every new login, so the feed
//! connects with the session quotes and history use (the one renewed in
//! this process, else the one stored at sign-in) and logs in only when
//! XTS refused its token and nobody renewed it since
//! (`MarketSessions::renew_unless_renewed`). A plain disconnect reconnects
//! with the token it had. A socket whose token another caller renewed
//! meanwhile goes quiet without an error, so the feed compares the shared
//! token with its own whenever the manager asks whether it stalled
//! (`renewed_elsewhere`, web `_token_watch`) and reconnects with the new
//! one.

use super::{market_login_with, Connector, MarketSession, XtsFeed};
use crate::brokers::common::streaming::PrepareError;
use crate::brokers::families::xts::session::{market_data_user_id, SharedSession};
use crate::error::AppError;
use crate::security::Secret;

impl Connector {
    /// The session to connect with: the known one, unless XTS refused it
    /// (`stale`); then one renewed since, else a login of the feed's own,
    /// shared with quotes and history. The flag says whether this feed
    /// logged in.
    pub(super) async fn shared_session(
        &self,
        stale: Option<&str>,
    ) -> std::result::Result<(MarketSession, bool), PrepareError> {
        if stale.is_none() {
            if let Some(known) = self.known_session() {
                return Ok((known, false));
            }
        }
        let (Some(shared), Some(keys)) = (&self.source.shared, &self.source.keys) else {
            return Err(PrepareError::AuthFailed(format!(
                "{} refused the live market data session. Log in to {} again.",
                self.cfg.name, self.cfg.name
            )));
        };
        let url = format!("{}{}", self.base_url, self.cfg.socket_login_path);
        let login = move || async move {
            let s = market_login_with(
                &self.http,
                self.cfg.id,
                &url,
                keys,
                self.cfg.socket_login_source,
            )
            .await?;
            if s.user_id.is_empty() {
                return Err(AppError::Broker("market data login named no user".into()));
            }
            Ok(SharedSession {
                token: Secret::new(s.token.as_str()),
                user_id: s.user_id,
            })
        };
        match shared.renew_unless_renewed(stale, login).await {
            Ok((s, fresh)) => {
                if fresh {
                    tracing::info!(
                        broker = self.cfg.id,
                        "Market data session renewed by the feed"
                    );
                }
                let user_id = market_data_user_id(s.token.expose()).unwrap_or(s.user_id);
                Ok((
                    MarketSession {
                        token: s.token.expose().to_string(),
                        user_id,
                    },
                    fresh,
                ))
            }
            Err(AppError::Auth(m)) => Err(PrepareError::AuthFailed(m)),
            Err(_) => Err(PrepareError::Unavailable),
        }
    }
}

impl XtsFeed {
    /// Whether a refused token is one another login replaced, which the feed
    /// renews; one it has just logged in for needs the trader.
    pub(super) fn may_renew(&self) -> bool {
        self.cfg.hooks.one_market_session && !self.fresh_login
    }

    /// Has another caller renewed the shared session since this socket
    /// connected? Its token is then dead, and the feed reconnects with the
    /// new one (a member with one session per key only).
    pub(super) fn renewed_elsewhere(&self) -> bool {
        if !self.cfg.hooks.one_market_session {
            return false;
        }
        let (Some(shared), Some((_, mine))) = (&self.connector.source.shared, &self.socket) else {
            return false;
        };
        let renewed = shared
            .current()
            .is_some_and(|s| s.token.expose() != mine.expose());
        if renewed {
            tracing::warn!(
                broker = self.cfg.id,
                "The market data session was renewed elsewhere; reconnecting with it"
            );
        }
        renewed
    }
}
