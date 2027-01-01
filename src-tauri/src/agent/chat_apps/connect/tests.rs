//! A connection as it is started and ended: what the settings page's tests
//! cannot hold still.

use super::connection::Connection;
use super::saved::{Identity, Tokens};
use super::{Live, Outside};
use crate::agent::tools::testkit::friday_morning;
use crate::brokers::BrokerRegistry;
use crate::messaging::channels::ChannelName;
use crate::security::Secret;
use crate::state::testing::{build, TestCtx};
use std::time::Duration;
use tokio::net::TcpListener;

pub(super) fn app() -> TestCtx {
    build(BrokerRegistry::new(), friday_morning())
}

fn live() -> Live {
    Live {
        app: ChannelName::Discord,
        tokens: Tokens {
            app: Secret::default(),
            bot: Secret::new("token"),
        },
        whose: Identity::default(),
    }
}

/// A gateway that answers nobody, and where it is.
async fn silent() -> (TcpListener, Outside) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let outside = Outside {
        discord_gateway: format!("ws://{}", listener.local_addr().unwrap()),
        first_wait: Duration::from_millis(10),
        ..Outside::default()
    };
    (listener, outside)
}

/// SECURITY: a sign-out locks the keys and then closes what runs. One that
/// was about to start then does not: it would answer with nobody signed in.
#[tokio::test]
async fn none_starts_once_the_keys_are_locked() {
    let t = app();
    let (_listener, outside) = silent().await;
    let connection = Connection::default();
    assert!(connection.start(&t.ctx, outside.clone(), live()).await);
    assert!(connection.live().is_some());
    t.ctx.security.lock_with(|| ());
    connection.close().await;
    assert!(!connection.start(&t.ctx, outside, live()).await);
    assert!(connection.live().is_none());
    assert!(!connection.standing().running);
}

#[tokio::test]
async fn none_starts_once_the_app_quits() {
    let t = app();
    let (_listener, outside) = silent().await;
    let connection = Connection::default();
    t.ctx.shutdown.cancel();
    assert!(!connection.start(&t.ctx, outside, live()).await);
    assert!(connection.live().is_none());
}

/// The web's
/// `test_a_stop_while_a_start_waits_for_the_earlier_one_means_it_never_starts`:
/// of everything done at once, only what came last stands, and nothing of the
/// others runs on.
#[tokio::test]
async fn what_came_last_stands() {
    let t = app();
    let (listener, outside) = silent().await;
    let connection = Connection::default();
    for _ in 0..20 {
        tokio::join!(
            connection.start(&t.ctx, outside.clone(), live()),
            connection.start(&t.ctx, outside.clone(), live()),
            connection.close(),
        );
        assert!(connection.live().is_none());
        assert!(!connection.standing().running);
    }
    drop(listener);
}

/// Dropped, it ends by itself.
#[tokio::test]
async fn a_dropped_connection_ends_its_task() {
    let t = app();
    let (listener, outside) = silent().await;
    let connection = Connection::default();
    connection.start(&t.ctx, outside, live()).await;
    let (mut socket, _) = listener.accept().await.unwrap();
    drop(connection);
    // What it had open is closed.
    let mut read = Vec::new();
    let reading = tokio::io::AsyncReadExt::read_to_end(&mut socket, &mut read);
    let ended = tokio::time::timeout(Duration::from_secs(5), reading).await;
    assert!(ended.is_ok(), "its socket stayed open");
}
