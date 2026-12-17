use crate::brokers::scripted;
use std::sync::Arc;

/// Only the e2e-broker test build changes an adapter, and only the one
/// in the Dhan (Sandbox) slot: every other build, the shipped one
/// included, opens with the very adapters it was given (the same
/// instances, not look-alikes).
#[test]
fn only_the_test_build_puts_the_scripted_broker_in_its_slot() {
    let production = crate::state::OpenOptions::production();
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
    let app = super::open_options().brokers;
    assert_eq!(app.ids(), given.ids());
}
