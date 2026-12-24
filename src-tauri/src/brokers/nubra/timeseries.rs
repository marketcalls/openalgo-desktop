//! The requests of a minute that Nubra's timeseries address takes. The charts
//! and the open interest of futures share them, and every send counts: one made
//! again because Nubra turned it away or its answer was lost included.

use super::market_data_v2::{answer_to, is_lost, Answer};
use super::{limiting, Api, MAX_ATTEMPTS};
use crate::brokers::common::outcome;
use crate::brokers::common::ratelimit::{Budget, Limits, Rolling, BUSY_MESSAGE};
use crate::brokers::types::AuthToken;
use crate::error::Result;
use reqwest::Method;
use serde_json::Value;
use std::time::Duration;
use tokio::time::Instant;

const PATH: &str = "/marketdata/v2/charts/timeseries";

/// Requests Nubra takes a minute.
const PER_MINUTE: u32 = 60;
/// How many of them the open interest of quotes may use, so that charts always
/// get the others however often quotes are polled.
const OPEN_INTEREST_PER_MINUTE: u32 = 30;
/// Requests after which a history counts as long.
const LONG_HISTORY: u32 = 25;
/// How long one request of a history waits for its turn at most. A full
/// minute has room again after that.
const TURN_WAIT: Duration = Duration::from_secs(60);

pub(super) struct Timeseries {
    minute: Budget,
    open_interest: Budget,
}

impl Timeseries {
    pub(super) fn new() -> Self {
        Self::taking(PER_MINUTE, OPEN_INTEREST_PER_MINUTE)
    }

    /// For tests that do not wait for a turn.
    pub(super) fn unlimited() -> Self {
        Self::taking(100_000, 100_000)
    }

    fn taking(a_minute: u32, open_interest: u32) -> Self {
        let per_minute = |max| {
            Budget::new(Limits {
                windows: vec![Rolling::per_minute(max)],
                per_day: None,
            })
        };
        Self {
            minute: per_minute(a_minute),
            open_interest: per_minute(open_interest),
        }
    }

    /// One request of a history that has sent `sent` before it, each of its
    /// sends waiting for its own turn.
    pub(super) async fn history(
        &self,
        api: &Api,
        auth: &AuthToken,
        body: &Value,
        sent: &mut u32,
    ) -> Result<Answer> {
        let mut answer = self.history_answer(api, auth, body, sent).await;
        if is_lost(&answer) {
            answer = self.history_answer(api, auth, body, sent).await;
        }
        let (status, v) = answer?;
        answer_to(status, v)
    }

    async fn history_answer(
        &self,
        api: &Api,
        auth: &AuthToken,
        body: &Value,
        sent: &mut u32,
    ) -> Result<(u16, Value)> {
        for attempt in 1..=MAX_ATTEMPTS {
            self.history_turn(*sent).await?;
            *sent += 1;
            let answer = self.send(api, auth, body, attempt).await?;
            if answer.0 != 429 {
                return Ok(answer);
            }
        }
        Err(limiting())
    }

    /// Wait for a history's next request. A history leaves room for the open
    /// interest of quotes (55 of the 60 a minute are its at most), and a long
    /// one for other charts too (45).
    async fn history_turn(&self, sent: u32) -> Result<()> {
        let mut limits = self.minute.limits();
        let left_free = if sent < LONG_HISTORY { 12 } else { 4 };
        for w in &mut limits.windows {
            w.max -= w.max / left_free;
        }
        let turn = self
            .minute
            .acquire_under(&limits, None, Instant::now() + TURN_WAIT);
        turn.await.map_err(|denied| {
            tracing::warn!("A Nubra history request found no turn: {:?}", denied);
            outcome::busy(BUSY_MESSAGE)
        })
    }

    /// One read of futures' open interest, `None` when it has no turn now. A
    /// quote waits neither for one nor after Nubra turned it away.
    pub(super) async fn open_interest(
        &self,
        api: &Api,
        auth: &AuthToken,
        body: &Value,
    ) -> Result<Option<Answer>> {
        if !self.open_interest_turn().await {
            return Ok(None);
        }
        let mut answer = self.send(api, auth, body, 1).await;
        if is_lost(&answer) && self.open_interest_turn().await {
            answer = self.send(api, auth, body, 1).await;
        }
        match answer? {
            (429, _) => Err(limiting()),
            (status, v) => answer_to(status, v).map(Some),
        }
    }

    async fn open_interest_turn(&self) -> bool {
        let turn = self
            .open_interest
            .acquire_with(Some(&self.minute), Instant::now());
        turn.await.is_ok()
    }

    /// Send a request whose turn has been taken. When Nubra turns it away, none
    /// goes out until the wait after this `attempt` is over.
    async fn send(
        &self,
        api: &Api,
        auth: &AuthToken,
        body: &Value,
        attempt: u32,
    ) -> Result<(u16, Value)> {
        let answer = api.send(Method::POST, PATH, auth, Some(body)).await?;
        if answer.0 == 429 {
            let wait = api.wait_after(attempt);
            tracing::warn!("Nubra is limiting history requests; none for {:?}", wait);
            self.minute.cool_down(Instant::now() + wait);
        }
        Ok(answer)
    }
}

#[cfg(test)]
mod tests;
