//! Which ID tokens are believed.

use super::*;
use crate::agent::chatgpt::identity::{Expected, Identity, Keys};

const ISSUER: &str = "https://issuer.test";
const NOW: f64 = 1_800_000_000.0;

fn want() -> Expected<'static> {
    Expected {
        issuer: ISSUER,
        client_id: "client-1",
        nonce: Some("nonce-1"),
        now: NOW,
        unexpired: true,
    }
}

fn good() -> Value {
    json!({"iss": ISSUER, "aud": "client-1", "sub": SUBJECT, "email": EMAIL,
           "nonce": "nonce-1", "iat": NOW, "exp": NOW + 600.0})
}

fn keys(signers: &[&Signer]) -> Keys {
    let list: Vec<Value> = signers.iter().map(|s| s.published()).collect();
    Keys::parse(json!({ "keys": list }).as_object().unwrap()).unwrap()
}

/// `good()` with one claim changed, or left out when `value` is null.
fn with(name: &str, value: Value) -> Value {
    let mut claims = good();
    match value {
        Value::Null => {
            claims.as_object_mut().unwrap().remove(name);
        }
        value => claims[name] = value,
    }
    claims
}

fn seen(who: Option<Identity>) -> Option<(String, Option<String>)> {
    who.map(|w| (w.subject, w.email))
}

#[test]
fn a_token_openai_signed_for_this_install_names_the_account() {
    let signer = Signer::new("key-1");
    let keys = keys(&[&signer]);
    let who = keys.verify(&signer.sign(&good()), &want());
    assert_eq!(seen(who), Some((SUBJECT.into(), Some(EMAIL.into()))));
    // A token for several names this install as the party it was issued to.
    for (claims, accepted) in [
        (json!(["client-1"]), true),
        (json!(["client-1", "other"]), false),
        (json!(["other"]), false),
    ] {
        let token = signer.sign(&with("aud", claims.clone()));
        assert_eq!(keys.verify(&token, &want()).is_some(), accepted, "{claims}");
    }
    let mut several = with("aud", json!(["client-1", "other"]));
    several["azp"] = json!("client-1");
    assert!(keys.verify(&signer.sign(&several), &want()).is_some());
}

#[test]
fn a_token_that_is_not_what_was_asked_for_is_refused() {
    let signer = Signer::new("key-1");
    let keys = keys(&[&signer]);
    for (name, value) in [
        ("iss", json!("https://issuer.test.example")),
        ("aud", json!("client-2")),
        ("aud", Value::Null),
        ("nonce", json!("nonce-2")),
        ("nonce", Value::Null),
        ("sub", json!("")),
        ("sub", Value::Null),
        ("sub", json!("x".repeat(513))),
        ("exp", json!(NOW - 31.0)),
        ("exp", Value::Null),
        ("iat", json!(NOW + 31.0)),
        ("iat", Value::Null),
        ("nbf", json!(NOW + 31.0)),
        ("nbf", json!("soon")),
    ] {
        let token = signer.sign(&with(name, value.clone()));
        assert!(keys.verify(&token, &want()).is_none(), "{name} {value}");
    }
    // Half a minute of difference between the clocks is allowed.
    for (name, value) in [
        ("exp", NOW - 29.0),
        ("iat", NOW + 29.0),
        ("nbf", NOW + 29.0),
    ] {
        let token = signer.sign(&with(name, json!(value)));
        assert!(keys.verify(&token, &want()).is_some(), "{name}");
    }
    // An email too long to be one is left out, not believed.
    let long = signer.sign(&with("email", json!("x".repeat(321))));
    assert_eq!(
        seen(keys.verify(&long, &want())),
        Some((SUBJECT.into(), None))
    );
    // Where an expired token may still name the account, it does.
    let old = signer.sign(&with("exp", json!(NOW - 9_000.0)));
    let late = Expected {
        unexpired: false,
        nonce: None,
        ..want()
    };
    assert!(keys.verify(&old, &late).is_some());
}

#[test]
fn a_signature_that_is_not_openais_is_refused() {
    let (ours, rogue) = (Signer::new("key-1"), Signer::new("key-1"));
    let keys = keys(&[&ours, &Signer::new("key-2")]);
    assert!(
        keys.verify(&rogue.sign(&good()), &want()).is_none(),
        "forged"
    );
    let good_token = ours.sign(&good());
    let (message, signature) = good_token.rsplit_once('.').unwrap();
    for header in [
        json!({"alg": "none", "kid": "key-1"}),
        json!({"alg": "HS256", "kid": "key-1"}),
        json!({"alg": "RS256", "kid": "key-1"}),
        json!({"alg": "ES256", "kid": "key-2"}),
        json!({"alg": "ES256"}),
        json!({"kid": "key-1"}),
        json!({"alg": "ES256", "kid": "key-1", "crit": ["exp"]}),
    ] {
        let token = ours.sign_with(header.clone(), &good());
        assert!(keys.verify(&token, &want()).is_none(), "{header}");
    }
    let claims = message.split_once('.').unwrap().1;
    let unsigned = b64(json!({"alg": "none", "kid": "key-1"}).to_string());
    for token in [
        format!("{unsigned}.{claims}."),
        format!("{message}."),
        message.to_string(),
        format!("{message}.x.{signature}"),
        format!("{good_token}."),
        String::new(),
        "x".repeat(70_000),
    ] {
        assert!(keys.verify(&token, &want()).is_none(), "{:.40}", token);
    }
}

#[test]
fn only_keys_this_app_can_check_with_are_read() {
    let signer = Signer::new("key-1");
    let changed = |name: &str, value: Value| {
        let mut key = signer.published();
        key[name] = value;
        json!({ "keys": [key] })
    };
    for body in [
        json!({}),
        json!({"keys": []}),
        json!({"keys": "none"}),
        changed("use", json!("enc")),
        changed("crv", json!("P-384")),
        changed("kty", json!("oct")),
        changed("alg", json!("ES384")),
        changed("kid", Value::Null),
        changed("x", json!("AAAA")),
    ] {
        assert!(Keys::parse(body.as_object().unwrap()).is_none(), "{body}");
    }
}

/// An RS256 token made once with OpenSSL (`openssl dgst -sha256 -sign`),
/// whose private key was thrown away: the public modulus and the signature.
const MODULUS: &[&str] = &[
    "pEIGav_qqXkJL8k2Tpa1USssIaJbfNW_A7vzYdqIgES_F3ZM_556X4NbwENUvdDHfzggBoJ7yKo_",
    "lzvIxnWygwvMYmAaMHWsivV-3leZ-DckjPM0xtF2Cd4sFN8aGlYhm2jdlTTDRdZL-uUqiJrardOQ",
    "Zc5I0cWciuEnonwGhlsak1vZ-n2frl1jN4P3q19TylbOiQqN_8h81fiZtQXVteOT3UQxkA2x6RQk",
    "BrvFfjo2CxUf14sYFvuR0d56WwH3--PLjhN6IPDO6fdVfKNwLFm51PWnYSKAKvrsqbkhE6ST7ea8",
    "L7GEfg8vVnZGaViF3AO2KM583Pyt9KqnAN4-5Q",
];
const SIGNATURE: &[&str] = &[
    "oSXG9SptKL_T9s2O9xt4Y4CnwcEL3Oh31yA_acSqyZNih8HoWnXgPh-HdlOSITomuuoE-b_Wqk0_",
    "NawLmseurEUTbU_FpTtV07pc4wtsnNkKJKhqHU5kl8qQ9qGd3YuCHD5EoGxqLrxK9bkr7juqnXa_",
    "spyVT4AvtNQzgchJ4jRfJ6SgHJZR_eG4EQB__YPsX9LeL8k1hHpgRLuYfvs_E3dHl_A4KEdvrLvg",
    "BnwnciXKA-eZeGUth4J55QEMOLL6ikL4bXsHL2pwmj_unIBjn6vTdKxvCtUUu2FYa3nyzro_hJKR",
    "6ZtjbW83Zs_IPGLeajesKo9OpFr3bsw_M3ABqg",
];

#[test]
fn an_rs256_token_from_another_program_verifies() {
    let key = json!({"kty": "RSA", "kid": "rsa-1", "n": MODULUS.concat(), "e": "AQAB"});
    let keys = Keys::parse(json!({ "keys": [key] }).as_object().unwrap()).unwrap();
    let token = |subject: &str| {
        let claims = format!(
            r#"{{"aud":"client-1","exp":4102444800,"iat":1700000000,"iss":"https://issuer.test","sub":"{subject}"}}"#
        );
        let header = b64(r#"{"alg":"RS256","kid":"rsa-1"}"#);
        format!("{}.{}.{}", header, b64(claims), SIGNATURE.concat())
    };
    let any_nonce = Expected {
        nonce: None,
        ..want()
    };
    let who = keys.verify(&token("trader-1"), &any_nonce);
    assert_eq!(seen(who), Some(("trader-1".into(), None)));
    assert!(keys.verify(&token("trader-2"), &any_nonce).is_none());
}
