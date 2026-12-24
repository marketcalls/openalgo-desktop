//! When the previous closes are read. What Nubra is sent for them is in
//! `tests/it/brokers_direct_batch_b/nubra_feed.rs`.

use super::*;
use crate::brokers::common::symbols::SymbolResolver;
use crate::brokers::nubra::market_data_v2::identified;
use crate::brokers::nubra::NubraBroker;

/// A feed's closes, every read of which fails before it reaches a network: the
/// API has no address.
struct Reads {
    closes: Closes,
    api: Api,
    auth: AuthToken,
    made: usize,
}

impl Reads {
    fn with_token(token: &str) -> Self {
        Self {
            closes: Closes::default(),
            api: NubraBroker::with_base_url(SymbolResolver::new(), "").api,
            auth: AuthToken::new(token),
            made: 0,
        }
    }

    /// Whether a read ends within `seconds`.
    async fn one_ends_within(&mut self, seconds: u64) -> bool {
        let Self {
            closes,
            api,
            auth,
            made,
        } = self;
        let ended = std::future::poll_fn(|cx| {
            closes.poll(cx, api, auth, || {
                *made += 1;
                let reliance = QuoteKey::new("NSE", "RELIANCE");
                identified(&reliance, "71878").into_iter().collect()
            })
        });
        match tokio::time::timeout(Duration::from_secs(seconds), ended).await {
            Ok(answer) => {
                assert!(answer.is_none(), "every read fails");
                true
            }
            Err(_) => false,
        }
    }
}

/// Every price finds the close still due after a read that failed. None of
/// them sends the read again before its wait is over.
#[tokio::test(start_paused = true)]
async fn prices_do_not_end_the_wait_after_a_failed_read() {
    let mut reads = Reads::with_token("token");
    reads.closes.subscribed();
    assert!(reads.one_ends_within(1).await);
    for _ in 0..59 {
        reads.closes.heard();
        assert!(!reads.one_ends_within(1).await);
    }
    assert_eq!(reads.made, 1);
    assert!(reads.one_ends_within(2).await, "the minute is over");
    assert_eq!(reads.made, 2);

    reads.closes.subscribed();
    assert!(
        reads.one_ends_within(1).await,
        "a new symbol waits for none"
    );
    assert_eq!(reads.made, 3);
}

/// An empty token is refused as an expired session is.
#[tokio::test(start_paused = true)]
async fn prices_do_not_send_a_refused_session_again() {
    let mut reads = Reads::with_token("");
    reads.closes.subscribed();
    assert!(reads.one_ends_within(1).await);
    reads.closes.heard();
    assert!(!reads.one_ends_within(3600).await);
    assert_eq!(reads.made, 1);

    reads.closes.subscribed();
    assert!(reads.one_ends_within(1).await);
}

/// The first price of a new day finds its close due.
#[tokio::test(start_paused = true)]
async fn a_price_starts_a_read_when_none_failed() {
    let mut reads = Reads::with_token("token");
    assert!(!reads.one_ends_within(3600).await);
    reads.closes.heard();
    assert!(reads.one_ends_within(1).await);
}
