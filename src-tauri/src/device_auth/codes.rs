//! User codes, device codes, refresh tokens, and the keyed digest they are
//! stored as (web `utils/device_auth/codes.py`).
//!
//! Nothing here is stored in the clear: device codes, user codes and
//! refresh tokens are kept only as [`digest`]s, an HMAC under the vault's
//! pepper (`security::hashing::device_digest`). A writer of the database
//! alone cannot plant the digest of a token it chose, and a fresh start
//! (a new pepper) leaves every stored digest dead. Desktop keys the digest
//! with the vault's pepper instead of the web's HKDF of `API_KEY_PEPPER`,
//! so a digest can only be computed while OpenAlgo is unlocked.

use crate::error::Result;
use crate::state::AppState;
use base64::Engine;
use rand::{Rng, RngCore};

/// RFC 8628 section 6.1: 20 consonants, no vowels (no words) and no 0/O or
/// 1/I.
pub const USER_CODE_ALPHABET: &str = "BCDFGHJKLMNPQRSTVWXZ";
pub const USER_CODE_LENGTH: usize = 8;
/// Lets secret scanners spot a refresh token.
pub const REFRESH_TOKEN_PREFIX: &str = "oadr_";
/// A presented code or token longer than this is not one this server
/// issued; it is refused before it is digested.
pub const MAX_PRESENTED_LENGTH: usize = 128;

fn random_url_safe(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    rand::rngs::OsRng.fill_bytes(&mut b);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

/// A fresh user code shown as `XXXX-XXXX` (about 34.6 bits).
pub fn new_user_code() -> String {
    let alphabet = USER_CODE_ALPHABET.as_bytes();
    let mut rng = rand::rngs::OsRng;
    let raw: String = (0..USER_CODE_LENGTH)
        .map(|_| alphabet[rng.gen_range(0..alphabet.len())] as char)
        .collect();
    format_user_code(&raw)
}

/// `BDKFQRTW` shown as `BDKF-QRTW`.
pub fn format_user_code(normalized: &str) -> String {
    let (a, b) = normalized.split_at(normalized.len().min(4));
    format!("{}-{}", a, b)
}

/// Uppercase, drop every character outside the alphabet, require 8 left:
/// `bdkf qrtw`, `BDKF-QRTW` and `bdkfqrtw` all give `BDKFQRTW`. Characters
/// outside the alphabet are dropped, never mapped, so a vowel or a digit
/// can only make a code too short. Input over 64 characters is refused.
pub fn normalize_user_code(raw: &str) -> Option<String> {
    if raw.chars().count() > 64 {
        return None;
    }
    let kept: String = raw
        .chars()
        .flat_map(char::to_uppercase)
        .filter(|c| USER_CODE_ALPHABET.contains(*c))
        .collect();
    (kept.len() == USER_CODE_LENGTH).then_some(kept)
}

/// The secret the device polls with: 256 bits, 43 url-safe characters.
pub fn new_device_code() -> String {
    random_url_safe(32)
}

/// `oadr_` plus 43 url-safe characters.
pub fn new_refresh_token() -> String {
    format!("{}{}", REFRESH_TOKEN_PREFIX, random_url_safe(32))
}

/// A signed-in device's public id (the token's `did`, the pages'
/// `device_id`): 16 random bytes, 22 characters.
pub fn new_public_id() -> String {
    random_url_safe(16)
}

/// An access token's `jti`: 16 random bytes.
pub fn new_jti() -> String {
    random_url_safe(16)
}

/// The keyed digest a code or token is stored and looked up by (64 hex).
/// `Err(Locked)` while OpenAlgo is locked.
pub fn digest(ctx: &AppState, value: &str) -> Result<String> {
    ctx.security.device_digest(value)
}

#[cfg(test)]
mod tests;
