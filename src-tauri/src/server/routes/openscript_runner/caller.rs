//! Who speaks on a page's channel: a live run's page or a short job's.
//!
//! SECURITY: these routes are public in the table, so anybody who reaches the
//! port can call them. The id and the secret are settled here, from the path and
//! the headers, before anything of a request's body is read: an extractor that
//! takes the body comes after this one and never runs for a stranger, who could
//! otherwise have the app hold as many megabytes as an answer may have for every
//! request at once.

use super::{gone, TOKEN_HEADER};
use crate::state::AppState;
use axum::{
    extract::{FromRequestParts, Path},
    http::request::Parts,
    response::{IntoResponse, Response},
};
use std::sync::Arc;

/// The page of a live run.
pub struct RunPage {
    pub run: String,
    pub token: String,
}

/// The page of a short script job.
pub struct JobPage {
    pub job: String,
    pub token: String,
    /// The largest answer its job may give.
    pub limit: usize,
}

/// Nobody who may speak here: what a page is told whose run or job is over.
pub struct Stranger;

impl IntoResponse for Stranger {
    fn into_response(self) -> Response {
        gone()
    }
}

/// The id in the path and the secret beside it.
async fn named(parts: &mut Parts, ctx: &Arc<AppState>) -> Result<(String, String), Stranger> {
    let Path(id) = Path::<String>::from_request_parts(parts, ctx)
        .await
        .map_err(|_| Stranger)?;
    let token = parts.headers.get(TOKEN_HEADER);
    let token = token.and_then(|value| value.to_str().ok());
    Ok((id, token.unwrap_or_default().to_string()))
}

impl FromRequestParts<Arc<AppState>> for RunPage {
    type Rejection = Stranger;

    async fn from_request_parts(
        parts: &mut Parts,
        ctx: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let (run, token) = named(parts, ctx).await?;
        if ctx.trading.runner.authenticate(&run, &token) {
            Ok(Self { run, token })
        } else {
            Err(Stranger)
        }
    }
}

impl FromRequestParts<Arc<AppState>> for JobPage {
    type Rejection = Stranger;

    async fn from_request_parts(
        parts: &mut Parts,
        ctx: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let (job, token) = named(parts, ctx).await?;
        match ctx.trading.jobs.page_answer_limit(&job, &token) {
            Some(limit) => Ok(Self { job, token, limit }),
            None => Err(Stranger),
        }
    }
}
