use super::*;
use crate::device_auth::tests::Fx;
use crate::security::hashing::device_digest;
use sha2::{Digest, Sha256};

fn url_safe(s: &str) -> bool {
    s.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Web test/test_device_auth_codes.py::test_alphabet_is_the_rfc_8628_consonants
#[test]
fn alphabet_is_the_rfc_8628_consonants() {
    assert_eq!(USER_CODE_ALPHABET, "BCDFGHJKLMNPQRSTVWXZ");
    let distinct: std::collections::HashSet<char> = USER_CODE_ALPHABET.chars().collect();
    assert_eq!(distinct.len(), 20);
}

/// Web test/test_device_auth_codes.py::test_every_user_code_matches_the_format
#[test]
fn every_user_code_matches_the_format() {
    let mut seen = std::collections::HashSet::new();
    for _ in 0..10_000 {
        let code = new_user_code();
        let (a, b) = code.split_once('-').expect("XXXX-XXXX");
        assert_eq!((a.len(), b.len()), (4, 4), "{}", code);
        assert!(
            a.chars()
                .chain(b.chars())
                .all(|c| USER_CODE_ALPHABET.contains(c)),
            "{}",
            code
        );
        seen.insert(code);
    }
    // 34.6 bits: 10,000 draws are all but certain to be distinct.
    assert!(seen.len() > 9_990);
}

/// Web test/test_device_auth_codes.py::test_normalize_accepts_spacing_and_case
#[test]
fn normalize_accepts_spacing_and_case() {
    for raw in ["bdkf qrtw", "BDKF-QRTW", "bdkfqrtw", " B-D-K-F Q.R.T.W "] {
        assert_eq!(
            normalize_user_code(raw).as_deref(),
            Some("BDKFQRTW"),
            "{}",
            raw
        );
    }
}

/// Web test/test_device_auth_codes.py::test_normalize_refuses_vowels_digits_and_wrong_lengths
#[test]
fn normalize_refuses_vowels_digits_and_wrong_lengths() {
    let long = "B".repeat(65);
    for raw in [
        "BDKF-QRTA",
        "BDKF-QRT1",
        "BDKF-QRT",
        "BDKF-QRTWX",
        "",
        "AEIOUAEI",
        &long,
    ] {
        assert_eq!(normalize_user_code(raw), None, "{}", raw);
    }
}

/// Web test/test_device_auth_codes.py::test_normalize_drops_vowels_and_digits_rather_than_mapping_them
#[test]
fn normalize_drops_vowels_and_digits_rather_than_mapping_them() {
    // Dropping, not mapping, means an "O" never stands for a "0".
    assert_eq!(
        normalize_user_code("BDKF0QRTW").as_deref(),
        Some("BDKFQRTW")
    );
    assert_eq!(
        normalize_user_code("BDKFOQRTW").as_deref(),
        Some("BDKFQRTW")
    );
}

/// Web test/test_device_auth_codes.py::test_format_user_code
#[test]
fn format_user_code_inserts_the_dash() {
    assert_eq!(format_user_code("BDKFQRTW"), "BDKF-QRTW");
}

/// Web test/test_device_auth_codes.py::test_device_code_is_43_url_safe_characters
#[test]
fn device_code_is_43_url_safe_characters() {
    for _ in 0..50 {
        let code = new_device_code();
        assert_eq!(code.len(), 43);
        assert!(url_safe(&code), "{}", code);
    }
}

/// Web test/test_device_auth_codes.py::test_refresh_token_has_its_prefix
#[test]
fn refresh_token_has_its_prefix() {
    let token = new_refresh_token();
    let rest = token.strip_prefix("oadr_").expect("prefix");
    assert_eq!(rest.len(), 43);
    assert!(url_safe(rest));
    assert_eq!(new_public_id().len(), 22);
    assert_eq!(new_jti().len(), 22);
}

/// Web test/test_device_auth_codes.py::test_digest_is_stable_for_one_pepper
#[test]
fn digest_is_stable_for_one_pepper() {
    let pepper = [7u8; 32];
    let a = device_digest(&pepper, "BDKFQRTW");
    assert_eq!(a, device_digest(&pepper, "BDKFQRTW"));
    assert_eq!(a.len(), 64);
    assert!(a
        .chars()
        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    assert_ne!(a, device_digest(&pepper, "BDKFQRTX"));
}

/// Web test/test_device_auth_codes.py::test_digest_differs_under_another_pepper
/// (Desktop: a fresh start's new pepper leaves every stored digest dead).
#[test]
fn digest_differs_under_another_pepper() {
    assert_ne!(
        device_digest(&[7u8; 32], "oadr_value"),
        device_digest(&[8u8; 32], "oadr_value")
    );
}

/// Web test/test_device_auth_codes.py::test_digest_is_not_a_plain_sha256,
/// and Desktop: not the API key's lookup either (its own namespace).
#[test]
fn digest_is_not_a_plain_sha256_nor_the_api_key_lookup() {
    let pepper = [7u8; 32];
    let value = "oadr_value";
    let d = device_digest(&pepper, value);
    assert_ne!(d, hex::encode(Sha256::digest(value.as_bytes())));
    assert_ne!(d, crate::security::hashing::lookup_hmac(&pepper, value));
}

/// Web test/test_device_auth_codes.py::test_digest_refuses_without_a_long_pepper:
/// Desktop keys the digest with the vault's pepper, so it refuses while
/// OpenAlgo is locked.
#[tokio::test]
async fn digest_refuses_while_locked() {
    let fx = Fx::off();
    assert!(digest(fx.ctx(), "x").is_ok());
    fx.ctx().security.lock();
    assert!(matches!(
        digest(fx.ctx(), "x"),
        Err(crate::error::AppError::Locked)
    ));
}
