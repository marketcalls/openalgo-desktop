use super::*;
use serde_json::json;

/// Web test_device_auth_api_gate.py::test_request_carries_api_key_reads_body_query_and_header.
#[test]
fn a_key_is_found_in_the_body_the_query_or_the_header() {
    let uri: Uri = "/api/v1/ticker/NSE:SBIN?interval=D".parse().unwrap();
    assert!(!key_outside_body(&HeaderMap::new(), &uri));
    let keyed: Uri = "/api/v1/ticker/NSE:SBIN?interval=D&apikey=k"
        .parse()
        .unwrap();
    assert!(key_outside_body(&HeaderMap::new(), &keyed));
    let mut headers = HeaderMap::new();
    headers.insert("X-API-KEY", "k".parse().unwrap());
    assert!(key_outside_body(&headers, &uri));
    assert!(DeviceBody::parse(br#"{"apikey": "k"}"#).names_api_key());
    assert!(!DeviceBody::parse(br#"{"symbol": "SBIN"}"#).names_api_key());
    assert!(!DeviceBody::parse(br#"[{"apikey": "k"}]"#).names_api_key());
}

/// Web test_device_auth_api_gate.py::test_werkzeug_contract_for_bodies_and_args:
/// an empty body is an empty object; a list, a string or junk is not one.
#[test]
fn an_empty_body_is_an_object_and_anything_else_is_not() {
    assert_eq!(DeviceBody::parse(b"").into_object(), Some(Map::new()));
    assert_eq!(DeviceBody::parse(b"  \n").into_object(), Some(Map::new()));
    for junk in [&b"[1]"[..], b"\"s\"", b"3", b"{nope"] {
        assert_eq!(DeviceBody::parse(junk), DeviceBody::NotAnObject);
    }
}

/// Web test_device_auth_api_gate.py::test_a_device_get_reaches_its_service_with_the_key_in_args
/// and ::test_a_device_order_reaches_the_service_with_the_accounts_key.
#[test]
fn the_key_goes_first_in_a_query_and_into_a_body() {
    let uri: Uri = "/api/v1/ticker/NSE:SBIN?interval=D".parse().unwrap();
    let keyed = uri_with_key(&uri, "a b+c").unwrap();
    assert_eq!(
        keyed.to_string(),
        "/api/v1/ticker/NSE:SBIN?apikey=a+b%2Bc&interval=D"
    );
    let bare: Uri = "/api/v1/instruments".parse().unwrap();
    assert_eq!(
        uri_with_key(&bare, "k").unwrap().to_string(),
        "/api/v1/instruments?apikey=k"
    );
    let body = json!({"symbol": "SBIN"}).as_object().unwrap().clone();
    let sent: Value = serde_json::from_slice(&body_with_key(body, "k")).unwrap();
    assert_eq!(sent, json!({"symbol": "SBIN", "apikey": "k"}));
}

/// Web test_device_auth_api_gate.py::test_an_order_writes_one_api_write_line_and_no_body:
/// the hash is the web's (`json.dumps(sort_keys=True, separators=(",", ":"))`,
/// SHA-256, 16 hex) and never covers the key.
#[test]
fn the_params_hash_is_the_webs() {
    let body = json!({"symbol": "SBIN", "apikey": "k", "quantity": 1, "note": "é"});
    // Python: hashlib.sha256(json.dumps(body, sort_keys=True,
    // separators=(",", ":")).encode()).hexdigest()[:16], without "apikey".
    assert_eq!(params_hash(body.as_object().unwrap()), "8ec24ee57f8e5164");
}
