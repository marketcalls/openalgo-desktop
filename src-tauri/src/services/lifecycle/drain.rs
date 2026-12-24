//! What a quit waits for: the orders on their way.
//!
//! When OpenAlgo closes, nothing new is begun and what has begun is
//! finished: a request at the broker is answered and recorded, a square-off
//! sends the exit of every leg, a pass over the order book ends. Each owner
//! of such work has a `finish(deadline)`, and `AppState::shutdown` waits for
//! all of them at once, with one deadline between them; only the scalping
//! stops go on protecting until the others are done (`RiskMonitor::finish`).
//! What is still running at the deadline is ended; an order without an
//! answer is looked for at the next start (`strategy::recovery`).

use std::time::Duration;
use tokio::task::JoinSet;
use tokio::time::Instant;

/// The longest that wait may take, for all of the owners together: a turn
/// at the broker's pacer (10 s) and a slow answer after it.
///
/// It fits the 35 s a server's stop has (`headless::serve::STOP_WITHIN`)
/// with every other step at its own limit: the market data feed 5 s, the
/// server 5 s, these 18 s, Flow 4 s (its runs, then its monitors) and the
/// bus 2 s make 34 s. The tunnel (10 s for its callers, 5 s to close), the
/// messaging bots (10 s) and the monitoring writer (3 s) begin to stop with
/// the quit, so they end within these 18 s. A database that is busy can
/// still hold the steps after this one past the 35 s; the stop is then cut
/// there, after the orders.
pub(crate) const FINISH_WITHIN: Duration = Duration::from_secs(18);

/// Wait until `deadline` for `tasks` to end by themselves, then end what is
/// left; how many that were.
pub(crate) async fn finish_tasks(tasks: &mut JoinSet<()>, deadline: Instant) -> usize {
    let ended = async { while tasks.join_next().await.is_some() {} };
    if tokio::time::timeout_at(deadline, ended).await.is_ok() {
        return 0;
    }
    let left = tasks.len();
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn tasks_end_by_themselves_until_the_deadline_and_are_ended_then() {
        let start = Instant::now();
        let deadline = start + Duration::from_secs(5);
        assert_eq!(finish_tasks(&mut JoinSet::new(), deadline).await, 0);
        assert_eq!(start.elapsed(), Duration::ZERO, "nothing runs: no wait");

        let mut tasks = JoinSet::new();
        tasks.spawn(tokio::time::sleep(Duration::from_secs(3)));
        assert_eq!(finish_tasks(&mut tasks, deadline).await, 0);
        assert_eq!(start.elapsed().as_secs(), 3);

        tasks.spawn(std::future::pending());
        assert_eq!(finish_tasks(&mut tasks, deadline).await, 1);
        assert_eq!(start.elapsed().as_secs(), 5);
        assert!(tasks.is_empty());
    }
}
