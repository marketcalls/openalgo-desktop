use crate::brokers::scripted;
use crate::state::OpenOptions;
use std::sync::Arc;

/// The options this build's app opens with, and those it starts from.
#[cfg(feature = "desktop")]
fn this_build() -> (OpenOptions, OpenOptions) {
    (super::open_options(), OpenOptions::production())
}

#[cfg(not(feature = "desktop"))]
fn this_build() -> (OpenOptions, OpenOptions) {
    (super::server_open_options(), OpenOptions::server())
}

/// Only the e2e-broker test build changes an adapter, and only the one
/// in the Dhan (Sandbox) slot: every other build, the shipped one
/// included, opens with the very adapters it was given (the same
/// instances, not look-alikes).
#[test]
fn only_the_test_build_puts_the_scripted_broker_in_its_slot() {
    let (app, production) = this_build();
    let given = production.brokers.clone();
    let opened = super::with_test_brokers(production).brokers;
    assert_eq!(opened.ids(), given.ids());
    let test_build = cfg!(feature = "e2e-broker");
    for id in given.ids() {
        let (got, was) = (opened.get(&id).unwrap(), given.get(&id).unwrap());
        let replaced = test_build && id == scripted::SLOT;
        assert_eq!(Arc::ptr_eq(&got, &was), !replaced, "{}", id);
    }
    let slot = opened.get(scripted::SLOT).unwrap();
    assert_eq!(
        slot.name(),
        if test_build { "Mock" } else { "Dhan Sandbox" }
    );
    // The app opens with exactly these.
    assert_eq!(app.brokers.ids(), given.ids());
}

/// W3: the server opens with the keystore that holds nothing, never the
/// OS keychain, and the app it opens starts locked.
#[cfg(feature = "server")]
#[test]
fn the_server_opens_without_a_keychain() {
    let opts = super::server_open_options();
    assert_eq!(opts.keystore.kind(), "none");
    assert!(!opts.keystore.harness_keys());
}

/// The desktop still reads an earlier build's keychain (KEY-01).
#[cfg(feature = "desktop")]
#[test]
fn the_desktop_opens_with_the_os_keychain() {
    assert_eq!(super::open_options().keystore.kind(), "keychain");
}

/// genai logs a refused request with the provider's whole answer, at error,
/// and that answer may quote the API key. No line of its own is kept.
#[test]
fn the_model_clients_own_lines_are_not_kept() {
    for development in [true, false] {
        let filter = tracing_subscriber::EnvFilter::new(super::log_filter(development));
        let subscriber = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(std::io::sink)
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            assert!(
                !tracing::enabled!(target: "genai::adapter::adapters::openai::streamer", tracing::Level::ERROR),
                "development={}",
                development
            );
            assert!(
                tracing::enabled!(target: "openalgo_desktop_lib::agent", tracing::Level::WARN),
                "the run's own line is kept"
            );
        });
    }
}
