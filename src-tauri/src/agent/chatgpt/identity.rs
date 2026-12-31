//! Who a sign-in belongs to: OpenAI's signed ID token, checked before a
//! word of it is believed.
//!
//! Only RS256 and ES256 are accepted, each with a key of its own kind, so a
//! token cannot choose a weaker check (`none`, or a public key used as a
//! shared secret). `ring` checks the signature; it is the library TLS
//! already uses here.

use super::oauth::MAX_TEXT;
use base64::Engine;
use ring::signature;
use serde_json::{Map, Value};
use subtle::ConstantTimeEq;

/// How far OpenAI's clock and this computer's may differ.
const LEEWAY_SECONDS: f64 = 30.0;

/// The verified account. No `Debug`: it is the trader's.
pub struct Identity {
    pub subject: String,
    pub email: Option<String>,
    pub issued_at: f64,
    pub expires_at: f64,
}

/// What an ID token has to say to be accepted.
pub struct Expected<'a> {
    pub issuer: &'a str,
    pub client_id: &'a str,
    /// This sign-in's nonce; a renewed token and one made on another
    /// computer have none to compare.
    pub nonce: Option<&'a str>,
    /// Unix seconds.
    pub now: f64,
    /// Whether an expired token is refused. When it is not, everything else
    /// is still checked and the caller decides what the expiry means.
    pub unexpired: bool,
}

enum Material {
    Rsa {
        n: Vec<u8>,
        e: Vec<u8>,
    },
    /// An uncompressed P-256 point.
    P256(Vec<u8>),
}

struct Key {
    id: String,
    material: Material,
}

/// OpenAI's published keys.
pub struct Keys(Vec<Key>);

fn decode(text: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(text)
        .ok()
}

fn object(part: &str) -> Option<Map<String, Value>> {
    match serde_json::from_slice(&decode(part)?).ok()? {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

impl Key {
    /// A signing key this app can use, else `None`.
    fn parse(entry: &Value) -> Option<Key> {
        let text = |name: &str| entry.get(name).and_then(Value::as_str);
        if text("use").is_some_and(|u| u != "sig") {
            return None;
        }
        let (material, algorithm) = match text("kty")? {
            "RSA" => {
                let (n, e) = (decode(text("n")?)?, decode(text("e")?)?);
                (Material::Rsa { n, e }, "RS256")
            }
            "EC" if text("crv") == Some("P-256") => {
                let (x, y) = (decode(text("x")?)?, decode(text("y")?)?);
                if x.len() != 32 || y.len() != 32 {
                    return None;
                }
                (
                    Material::P256([&[4u8][..], x.as_slice(), y.as_slice()].concat()),
                    "ES256",
                )
            }
            _ => return None,
        };
        if text("alg").is_some_and(|a| a != algorithm) {
            return None;
        }
        Some(Key {
            id: text("kid")?.to_string(),
            material,
        })
    }

    fn algorithm(&self) -> &'static str {
        match self.material {
            Material::Rsa { .. } => "RS256",
            Material::P256(_) => "ES256",
        }
    }

    fn signed(&self, message: &[u8], signature: &[u8]) -> bool {
        match &self.material {
            Material::Rsa { n, e } => signature::RsaPublicKeyComponents { n, e }
                .verify(&signature::RSA_PKCS1_2048_8192_SHA256, message, signature)
                .is_ok(),
            Material::P256(point) => {
                signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, point)
                    .verify(message, signature)
                    .is_ok()
            }
        }
    }
}

impl Keys {
    /// The usable keys of a JSON Web Key Set; `None` when it holds none.
    pub fn parse(body: &Map<String, Value>) -> Option<Keys> {
        let keys: Vec<Key> = body
            .get("keys")?
            .as_array()?
            .iter()
            .filter_map(Key::parse)
            .collect();
        (!keys.is_empty()).then_some(Keys(keys))
    }

    /// The account an ID token proves, or `None` when anything about it is
    /// not as `want` says.
    pub fn verify(&self, token: &str, want: &Expected<'_>) -> Option<Identity> {
        if token.len() > MAX_TEXT {
            return None;
        }
        let claims = self.signed_claims(token)?;
        check_audience(&claims, want.client_id)?;
        if claims.get("iss").and_then(Value::as_str) != Some(want.issuer) {
            return None;
        }
        let (issued_at, expires_at) = check_times(&claims, want)?;
        if let Some(nonce) = want.nonce {
            let seen = claims.get("nonce").and_then(Value::as_str)?;
            if !bool::from(seen.as_bytes().ct_eq(nonce.as_bytes())) {
                return None;
            }
        }
        let text = |name: &str, longest: usize| {
            claims
                .get(name)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && s.chars().count() <= longest)
                .map(str::to_string)
        };
        Some(Identity {
            subject: text("sub", 512)?,
            email: text("email", 320),
            issued_at,
            expires_at,
        })
    }

    /// The claims of a token one of these keys signed.
    fn signed_claims(&self, token: &str) -> Option<Map<String, Value>> {
        let (message, signature) = token.rsplit_once('.')?;
        let (header, payload) = message.split_once('.')?;
        if payload.contains('.') {
            return None;
        }
        let header = object(header)?;
        // An extension that must be understood is one this app does not know.
        if header.contains_key("crit") {
            return None;
        }
        let text = |name: &str| header.get(name).and_then(Value::as_str);
        let (algorithm, id) = (text("alg")?, text("kid")?);
        let signature = decode(signature)?;
        self.0
            .iter()
            .filter(|k| k.id == id && k.algorithm() == algorithm)
            .any(|k| k.signed(message.as_bytes(), &signature))
            .then(|| object(payload))?
    }
}

/// The token is for this install's client id. A token for several has to
/// name this one as the party it was issued to.
fn check_audience(claims: &Map<String, Value>, client_id: &str) -> Option<()> {
    let ours = match claims.get("aud")? {
        Value::String(one) => one == client_id,
        Value::Array(many) => {
            many.iter().any(|a| a.as_str() == Some(client_id))
                && (many.len() == 1 || claims.get("azp").and_then(Value::as_str) == Some(client_id))
        }
        _ => false,
    };
    ours.then_some(())
}

/// When it was issued and when it expires, both present and sensible.
fn check_times(claims: &Map<String, Value>, want: &Expected<'_>) -> Option<(f64, f64)> {
    let number = |name: &str| claims.get(name).and_then(Value::as_f64);
    let (issued_at, expires_at) = (number("iat")?, number("exp")?);
    let ahead = want.now + LEEWAY_SECONDS;
    let too_early = match claims.get("nbf") {
        None => false,
        Some(v) => v.as_f64().is_none_or(|t| t > ahead),
    };
    let expired = want.unexpired && expires_at <= want.now - LEEWAY_SECONDS;
    (!too_early && !expired && issued_at <= ahead).then_some((issued_at, expires_at))
}
