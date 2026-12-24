//! Finding an order whose answer was lost, by the client tag it was sent
//! with (web `_recover_order_by_tag`: Zerodha openalgo#2305, Kotak #2552).
//!
//! The order is never sent again: only the order book is read, for a short
//! window, every 250 ms or as often as `read_book` lets it (XTS paces its
//! reads to the documented rate). Found, the placement is accepted with the
//! broker's order id; not found, it stays uncertain (`with_client_tag`) for
//! the trader and the order reconciler. For an XTS member that returns no
//! tags the adapter names the row (`families::xts::lost_orders`).

use crate::brokers::types::{Standing, TaggedOrder, TiedBy};
use crate::error::Result;
use std::future::Future;
use std::time::Duration;

/// Pause between two reads of the order book while looking.
const RECOVERY_POLL: Duration = Duration::from_millis(250);

/// The id of the order sent with `tag`, if the order book `read_book`
/// returns shows it within `window`: a row with exactly that tag, the
/// broker's or its adapter's, and a non-empty order id. A book that could not
/// be read is logged and read again; each read is bounded by what is left of
/// the window.
pub(crate) async fn recover_by_tag<F, Fut>(
    broker_name: &str,
    tag: &str,
    window: Duration,
    mut read_book: F,
) -> Option<String>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<Vec<TaggedOrder>>>,
{
    let deadline = tokio::time::Instant::now() + window;
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(left, read_book()).await {
            Ok(Ok(book)) => {
                let found = book
                    .into_iter()
                    .find(|t| t.client_tag.as_deref() == Some(tag) && !t.order.order_id.is_empty());
                if let Some(t) = found {
                    let by = match t.standing {
                        Standing::Tied(by) => by,
                        _ => TiedBy::Tag,
                    };
                    tracing::warn!(
                        "Recovered {} order {} from the order book after its answer was lost, by {}",
                        broker_name,
                        t.order.order_id,
                        by
                    );
                    return Some(t.order.order_id);
                }
            }
            Ok(Err(e)) => tracing::warn!(
                "Could not read {}'s order book while looking for tag {}: {}",
                broker_name,
                tag,
                e.code()
            ),
            Err(_) => return None,
        }
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            return None;
        }
        tokio::time::sleep(left.min(RECOVERY_POLL)).await;
    }
}
