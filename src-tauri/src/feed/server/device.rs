//! A signed-in device on one feed connection (web
//! `websocket_proxy/server.py`: `_authenticate_device`,
//! `_reauthenticate_device`, `_drop_unallowed_subscriptions`, and
//! `device_auth.refusal`; design 9.3 and 9.4). The token rules are
//! `crate::device_auth::socket`; this is the session's part: the check of
//! every action, the sign-in and its renewal, and what the connection loop
//! does when a device's standing or the broker changes.
//!
//! Fail closed (the web's I-6): the user, the kind and the device are
//! recorded together before any broker step, an open socket never switches
//! between the API key and a token, and a signed-in socket whose kind is not
//! known is refused everything.

use super::session::Session;
use crate::device_auth::service::NOT_READY_LOCKED;
use crate::device_auth::socket::{self as ds, DeviceSocket, SocketRefusal, Standing, Verified};
use crate::device_auth::Scope;
use crate::feed::protocol::{self as p, code, py_str};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::time::Instant;

/// Longer than any access token lives (15 minutes): bounds the expiry
/// timer whatever a token says.
const MAX_TOKEN_LIFE: i64 = 86_400;

/// How a signed-in socket signed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AuthKind {
    ApiKey,
    Device,
}

impl Session {
    /// How this socket signed in, when it has.
    pub(super) fn signed_in_as(&self) -> Option<AuthKind> {
        self.user_id.as_ref().and(self.kind)
    }

    /// Why this socket may not run `action` now, as (code, sentence) (web
    /// `device_auth.refusal`): `None` when it may, or when it is an API-key
    /// socket or not signed in (the handlers then answer as before).
    pub(super) fn device_refusal(
        &self,
        action: Option<&str>,
    ) -> Option<(&'static str, &'static str)> {
        self.user_id.as_ref()?;
        let device = match (self.kind, &self.device) {
            (Some(AuthKind::ApiKey), _) => return None,
            (Some(AuthKind::Device), Some(device)) => device,
            _ => return Some((code::AUTHENTICATION_ERROR, ds::UNKNOWN_KIND)),
        };
        let Some(needed) = action.and_then(ds::needed_scope) else {
            return Some((code::NOT_PERMITTED, ds::NOT_FOR_DEVICES));
        };
        let needed = needed?;
        if device.lapsed(self.shared.auth.epoch_now()) {
            return Some((code::AUTHENTICATION_ERROR, ds::LAPSED));
        }
        (!device.scopes.contains(&needed)).then(|| (code::NOT_PERMITTED, ds::missing(needed)))
    }

    /// Answer an action the check refused, with the request's id.
    pub(super) fn refuse_action(
        &self,
        action: &Value,
        code: &str,
        sentence: &str,
        rid: Option<&Value>,
    ) {
        tracing::info!(
            "Device sign-in: live feed action {} refused on connection {} (device {}) from {}: {}",
            py_str(action),
            self.id,
            self.device
                .as_ref()
                .map_or("unknown", |d| d.grant_id.as_str()),
            self.address,
            sentence
        );
        self.error(code, sentence, rid);
    }

    /// `authenticate` with an `access_token` (web `_authenticate_device`).
    pub(super) async fn authenticate_device(&mut self, data: &Value) {
        if self.signed_in_as() == Some(AuthKind::ApiKey) {
            return self.error(code::AUTHENTICATION_ERROR, ds::OTHER_WAY, None);
        }
        let auth = self.shared.auth.clone();
        // Every sign-in passes the resource guard; the token is still
        // checked over it, and only an invalid one is then closed.
        let within_guard = auth.admit(self.caller);
        let token = data.get("access_token").and_then(Value::as_str);
        match auth.authenticate_device(token, &self.address).await {
            Verified::Device(device) => match self.device.clone() {
                Some(current) if self.signed_in_as() == Some(AuthKind::Device) => {
                    self.renew(current, device).await
                }
                _ => self.first_sign_in(device),
            },
            Verified::Refused(refusal) => self.refuse_sign_in(refusal, within_guard),
            // Nothing was checked: not counted. The app keeps its tokens and
            // stops the feed until OpenAlgo is unlocked (design R6).
            Verified::Locked => {
                self.error(code::AUTHENTICATION_ERROR, NOT_READY_LOCKED, None);
                self.close = Some(ds::CLOSE_LOCKED);
            }
            Verified::Fault => self.error(code::AUTHENTICATION_ERROR, ds::SERVER_FAULT, None),
        }
    }

    /// Record the device, and when its token's expiry closes the socket.
    fn hold(&mut self, device: DeviceSocket) {
        let left = device
            .exp
            .saturating_add(ds::EXPIRY_GRACE)
            .saturating_sub(self.shared.auth.epoch_now())
            .clamp(0, MAX_TOKEN_LIFE);
        self.device_deadline = Some(Instant::now() + Duration::from_secs(left.unsigned_abs()));
        self.device = Some(device);
        self.device_failures = 0;
    }

    /// A first device sign-in: the user, the kind and the device together,
    /// before any broker step. Without a broker session the socket stays
    /// signed in, as an API-key socket does (`BROKER_ERROR`).
    fn first_sign_in(&mut self, device: DeviceSocket) {
        tracing::info!(
            "Device sign-in: device {} signed in to the live feed on connection {} from {} (scopes: {})",
            device.grant_id,
            self.id,
            self.address,
            device.scope_list().join(" ")
        );
        let (username, scopes, exp) = (device.username.clone(), device.scope_list(), device.exp);
        self.user_id = Some(username.clone());
        self.kind = Some(AuthKind::Device);
        self.hold(device);
        let Some(broker) = self.shared.auth.broker() else {
            self.broker = None;
            return self.error(
                code::BROKER_ERROR,
                "No broker configuration found for user",
                None,
            );
        };
        self.shared
            .registry
            .set_identity(self.id, &username, &broker);
        self.shared.registry.source().resume();
        self.send(p::device_auth_ack(&broker, &username, &scopes, exp));
        self.broker = Some(broker);
    }

    /// A new token of the same device renews the socket's sign-in: the
    /// expiry and the scopes, without touching its broker or what it holds
    /// beyond what narrower scopes no longer allow (web
    /// `_reauthenticate_device`).
    async fn renew(&mut self, current: DeviceSocket, device: DeviceSocket) {
        if device.grant_id != current.grant_id || device.username != current.username {
            let refusal = SocketRefusal {
                grant_id: Some(device.grant_id),
                ..SocketRefusal::new(ds::OTHER_DEVICE, "other_device")
            };
            return self.refuse_sign_in(refusal, true);
        }
        tracing::info!(
            "Device sign-in: device {} renewed its live feed sign-in on connection {} from {} (scopes: {})",
            device.grant_id,
            self.id,
            self.address,
            device.scope_list().join(" ")
        );
        let (username, scopes, exp) = (device.username.clone(), device.scope_list(), device.exp);
        // Replaced before any await, so a sign-out arriving meanwhile is
        // not undone.
        self.hold(device);
        let dropped = self.drop_unallowed().await;
        self.send(p::device_renewed(&username, &scopes, exp, &dropped));
    }

    /// Answer a refused token (web `_refuse_device_sign_in`). Junk counts on
    /// the caller's failure budget, as an invalid API key does; a caller
    /// whose budget is spent, or that was over the resource guard, is closed
    /// after the answer. A renewal refused because this socket's own device
    /// was signed out closes it with 4403; the third refusal with 4401.
    fn refuse_sign_in(&mut self, refusal: SocketRefusal, within_guard: bool) {
        tracing::info!(
            "Device sign-in: live feed sign-in refused ({}) on connection {} for device {} from {}",
            refusal.reason,
            self.id,
            refusal.grant_id.as_deref().unwrap_or("unknown"),
            self.address
        );
        // Over a spent resource guard only a valid token keeps the socket:
        // any refusal closes it, not only junk.
        let mut close_now = !within_guard;
        if refusal.junk {
            let auth = &self.shared.auth;
            let spent = auth.spent(self.caller);
            if !spent {
                auth.failed(self.caller);
            }
            close_now |= spent;
        }
        self.error(code::AUTHENTICATION_ERROR, refusal.message, None);
        self.device_failures = self.device_failures.saturating_add(1);
        let own_signed_out = refusal.reason == "signed_out"
            && self.signed_in_as() == Some(AuthKind::Device)
            && self.device.as_ref().map(|d| &d.grant_id) == refusal.grant_id.as_ref();
        if own_signed_out {
            self.close = Some(ds::CLOSE_SIGNED_OUT);
        } else if close_now || self.device_failures >= ds::MAX_AUTH_FAILURES {
            self.close = Some(ds::CLOSE_FAILED);
        }
    }

    /// Drop what the socket's scopes no longer allow, and name those scopes
    /// (web `_drop_unallowed_subscriptions`): without Market data its
    /// subscriptions go as `unsubscribe_all` releases them (answered), and
    /// whatever the broker kept stops reaching it; without Account its order
    /// updates stop.
    async fn drop_unallowed(&mut self) -> Vec<&'static str> {
        let Some(scopes) = self.device.as_ref().map(|d| d.scopes.clone()) else {
            return Vec::new();
        };
        let mut dropped = Vec::new();
        let (subscribed, orders) = self.shared.registry.holdings(self.id);
        if !scopes.contains(&Scope::ReadMarket) && subscribed {
            if self.broker.is_some() {
                if let Err(msg) = self
                    .unsubscribe(&json!({"action": "unsubscribe_all"}))
                    .await
                {
                    self.error(code::SERVER_ERROR, &msg, None);
                }
            }
            self.shared.registry.drop_subscriptions(self.id);
            dropped.push(Scope::ReadMarket.as_str());
        }
        if !scopes.contains(&Scope::ReadAccount) && orders {
            self.shared.registry.set_orders(self.id, false);
            dropped.push(Scope::ReadAccount.as_str());
        }
        if !dropped.is_empty() {
            tracing::info!(
                "Device sign-in: live feed connection {}: dropped what {} allowed, no longer granted",
                self.id,
                dropped.join(" ")
            );
        }
        dropped
    }

    /// Re-read a device socket's standing (a sign-out, the switch, a lock,
    /// a wake): the close to send, or `None` to keep it, with what narrower
    /// scopes no longer allow dropped. In process, so no announcement is
    /// lost (the web sweeps for the ones its bus dropped).
    pub(super) async fn recheck_device(&mut self) -> Option<(u16, &'static str)> {
        let device = self.device.clone()?;
        let close = match self.shared.auth.device_standing(&device).await {
            Standing::Live(scopes) => {
                if scopes != device.scopes {
                    if let Some(d) = self.device.as_mut() {
                        d.scopes = scopes;
                    }
                    self.drop_unallowed().await;
                }
                return None;
            }
            Standing::Locked => ds::CLOSE_LOCKED,
            Standing::TurnedOff => ds::CLOSE_TURNED_OFF,
            Standing::SignedOut => ds::CLOSE_SIGNED_OUT,
            Standing::Lapsed => ds::CLOSE_EXPIRED,
        };
        tracing::info!(
            "Device sign-in: closing live feed connection {} of device {} from {}: {}",
            self.id,
            device.grant_id,
            self.address,
            close.1
        );
        // Nothing more passes the action check while the close completes.
        self.device = None;
        Some(close)
    }

    /// The broker credentials changed under a device socket: closed 4403
    /// when its device may no longer stream (OpenAlgo locked, signed out,
    /// turned off), else 1012 so the app reconnects at once to the new
    /// session, with no error frame (web openalgo#2277).
    pub(super) async fn device_after_broker_change(&mut self) -> (u16, &'static str) {
        self.recheck_device()
            .await
            .unwrap_or(ds::CLOSE_BROKER_CHANGED)
    }
}
