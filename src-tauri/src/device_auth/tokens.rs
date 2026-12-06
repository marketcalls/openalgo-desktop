//! Device access tokens: compact JWS, EdDSA (Ed25519), the web's `at+jwt`
//! header and claims (web `utils/device_auth/tokens.py`; Desktop signs
//! EdDSA where the web signs RS256, decision 2026-12-03: the app treats
//! the token as opaque).
//!
//! ```text
//! header  {"alg":"EdDSA","kid":"<kid>","typ":"at+jwt"}
//! payload {"aud":"urn:openalgo:api","client_id":"openalgo-mobile","did":"<device id>",
//!          "exp":<s>,"iat":<s>,"iss":"urn:openalgo:device-auth","jti":"<jti>",
//!          "scope":"read:market read:account","sub":"<username>"}
//! ```
//!
//! Hand-written and strict: no JWT crate, one algorithm, the signature
//! checked before any claim and before the caller reads the database.

use super::signing_key::{self, KeyRefusal};
use crate::error::Result;
use crate::state::AppState;
use base64::Engine;
use serde_json::{json, Map, Value};

pub const ISSUER: &str = "urn:openalgo:device-auth";
pub const AUDIENCE: &str = "urn:openalgo:api";
pub const TOKEN_TYPE: &str = "at+jwt";
pub const ALGORITHM: &str = "EdDSA";
/// An access token lives 15 minutes.
pub const ACCESS_TTL: i64 = 900;
/// Clock leeway on `iat` and `exp`.
pub const LEEWAY: i64 = 30;
/// A longer string is not a token this server issued.
pub const MAX_TOKEN_LENGTH: usize = 4096;

const B64URL: base64::engine::GeneralPurpose = base64::engine::general_purpose::URL_SAFE_NO_PAD;

/// A device access token's claims, as verified.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claims {
    /// The OpenAlgo username.
    pub sub: String,
    pub client_id: String,
    /// The device's public id.
    pub did: String,
    /// Space-separated scopes (may be empty).
    pub scope: String,
    pub iat: i64,
    pub exp: i64,
    pub jti: String,
}

/// A token just issued.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issued {
    pub token: String,
    pub expires_in: i64,
    pub jti: String,
}

/// What a token is issued for.
pub struct TokenFor<'a> {
    pub username: &'a str,
    pub client_id: &'a str,
    pub device_id: &'a str,
    pub scope: &'a str,
    /// Epoch seconds the token must not outlive (the end of a Trading
    /// approval), if any.
    pub not_after: Option<i64>,
}

/// Mint a device access token: 15 minutes, never past `not_after`. A
/// `not_after` already passed issues nothing (`Err`).
pub fn issue(ctx: &AppState, t: &TokenFor<'_>) -> Result<Issued> {
    let now = ctx.now().timestamp();
    let mut exp = now + ACCESS_TTL;
    if let Some(not_after) = t.not_after {
        if not_after <= now {
            return Err(crate::error::AppError::Validation(
                "the device's Trading period has already ended".into(),
            ));
        }
        exp = exp.min(not_after);
    }
    let key = signing_key::ensure_active(ctx)?;
    let jti = super::codes::new_jti();
    let header = json!({"alg": ALGORITHM, "kid": key.kid, "typ": TOKEN_TYPE});
    let payload = json!({
        "iss": ISSUER,
        "aud": AUDIENCE,
        "sub": t.username,
        "client_id": t.client_id,
        "did": t.device_id,
        "scope": t.scope,
        "iat": now,
        "exp": exp,
        "jti": jti,
    });
    let signing_input = format!(
        "{}.{}",
        B64URL.encode(header.to_string()),
        B64URL.encode(payload.to_string())
    );
    let signature = key.sign(signing_input.as_bytes());
    Ok(Issued {
        token: format!("{}.{}", signing_input, B64URL.encode(signature)),
        expires_in: exp - now,
        jti,
    })
}

/// Why a token was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenError {
    /// Not a token at all.
    Malformed,
    /// Not signed by a trusted key (an unknown key or a forbidden algorithm
    /// included).
    BadSignature,
    /// Genuine, but past `exp` plus the leeway.
    Expired,
    /// Genuinely signed but not a device access token, or a claim missing.
    WrongToken,
    /// OpenAlgo is locked: nothing can be checked (never a bad signature).
    Locked,
    /// The key could not be read: try again, never "signed out".
    Unavailable,
}

impl TokenError {
    /// Junk counts toward the caller's failure budget and the monitor's
    /// invalid-key count; a genuine token that expired never does.
    pub fn is_junk(self) -> bool {
        matches!(self, TokenError::Malformed | TokenError::BadSignature)
    }
}

fn decode_object(segment: &str) -> Option<Map<String, Value>> {
    let bytes = B64URL.decode(segment).ok()?;
    match serde_json::from_slice::<Value>(&bytes).ok()? {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

fn string_claim(claims: &Map<String, Value>, name: &str, may_be_empty: bool) -> Option<String> {
    match claims.get(name) {
        Some(Value::String(s)) if may_be_empty || !s.is_empty() => Some(s.clone()),
        _ => None,
    }
}

/// Verify a device access token and return its claims. Order: shape, the
/// key by `kid`, the signature, then type, issuer, audience and claims,
/// then expiry (30 s leeway).
pub fn verify(ctx: &AppState, token: &str) -> std::result::Result<Claims, TokenError> {
    if token.is_empty() || token.len() > MAX_TOKEN_LENGTH {
        return Err(TokenError::Malformed);
    }
    let parts: Vec<&str> = token.split('.').collect();
    let [h, p, s] = parts.as_slice() else {
        return Err(TokenError::Malformed);
    };
    let header = decode_object(h).ok_or(TokenError::Malformed)?;
    let kid = match (header.get("alg"), header.get("kid")) {
        (Some(Value::String(alg)), Some(Value::String(kid)))
            if alg == ALGORITHM && !kid.is_empty() =>
        {
            kid.clone()
        }
        _ => return Err(TokenError::BadSignature),
    };
    let key = signing_key::trusted(ctx, &kid).map_err(|r| match r {
        KeyRefusal::Unknown => TokenError::BadSignature,
        KeyRefusal::Locked => TokenError::Locked,
        KeyRefusal::Unavailable => TokenError::Unavailable,
    })?;
    let signature = B64URL.decode(s).map_err(|_| TokenError::Malformed)?;
    let signature: [u8; 64] = signature
        .as_slice()
        .try_into()
        .map_err(|_| TokenError::BadSignature)?;
    let signing_input = &token[..h.len() + 1 + p.len()];
    if !key.verifies(signing_input.as_bytes(), &signature) {
        return Err(TokenError::BadSignature);
    }
    let claims = decode_object(p).ok_or(TokenError::WrongToken)?;
    check_claims(ctx, &header, &claims)
}

fn check_claims(
    ctx: &AppState,
    header: &Map<String, Value>,
    claims: &Map<String, Value>,
) -> std::result::Result<Claims, TokenError> {
    let is = |m: &Map<String, Value>, k: &str, v: &str| m.get(k).and_then(Value::as_str) == Some(v);
    if !is(header, "typ", TOKEN_TYPE) || !is(claims, "iss", ISSUER) || !is(claims, "aud", AUDIENCE)
    {
        return Err(TokenError::WrongToken);
    }
    let text =
        |name: &str, empty: bool| string_claim(claims, name, empty).ok_or(TokenError::WrongToken);
    let int = |name: &str| match claims.get(name) {
        Some(Value::Number(n)) => n.as_i64().ok_or(TokenError::WrongToken),
        _ => Err(TokenError::WrongToken),
    };
    let out = Claims {
        sub: text("sub", false)?,
        did: text("did", false)?,
        client_id: text("client_id", false)?,
        scope: text("scope", true)?,
        jti: text("jti", false)?,
        exp: int("exp")?,
        iat: int("iat")?,
    };
    let now = ctx.now().timestamp();
    if out.iat > now.saturating_add(LEEWAY) {
        return Err(TokenError::WrongToken);
    }
    if out.exp.saturating_add(LEEWAY) < now {
        return Err(TokenError::Expired);
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
