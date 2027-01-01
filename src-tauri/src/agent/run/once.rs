//! One model call for a chat outside its answers, such as the summary of its
//! earlier turns (the web's `compaction.ask_once`): instructions and a
//! request in, text out. No tool is offered, so nothing can be asked for,
//! and no reasoning effort is sent. Streamed, because a ChatGPT plan answers
//! no other way.

use super::client::{ModelClient, StreamOpenError};
use super::errors::{log_call_failed, read_genai_error};
use super::sent_key::SentKey;
use super::turn::broke_off;
use super::usage::{Totals, UsageMeter};
use crate::agent::contract::frames::{Frame, Usage};
use crate::agent::contract::model::ResolvedModel;
use crate::agent::providers::prompt_cache;
use futures_util::StreamExt;
use genai::chat::{ChatMessage, ChatStreamEvent, StreamEnd};

/// What the model answered.
#[derive(Debug, Default)]
pub struct Said {
    /// Its words; empty when the call failed, which the log explains.
    pub text: String,
    /// What the call used, where the provider said so: it is paid for
    /// whether or not the words were any good.
    pub usage: Option<Usage>,
}

/// Ask `model` once. The key the request took is kept out of the answer and
/// the log, as in a turn.
pub async fn ask_once(
    client: &ModelClient,
    model: ResolvedModel,
    instructions: &str,
    request: String,
) -> Said {
    let (model, sent) = SentKey::watch(model);
    let Some(end) = listen(client, &model, &sent, instructions, request).await else {
        return Said::default();
    };
    let usage = end.captured_usage.as_ref().and_then(|used| {
        match UsageMeter::new(&model).record(Totals::from_genai(used), &model) {
            Some(Frame::Usage(usage)) => Some(usage),
            _ => None,
        }
    });
    if broke_off(&end) {
        log_call_failed("It broke off the answer.", &sent);
        return Said {
            text: String::new(),
            usage,
        };
    }
    let text = end
        .captured_content
        .map(|answer| sent.cover_answer(answer).texts().concat())
        .unwrap_or_default();
    Said {
        text: text.trim().to_string(),
        usage,
    }
}

/// The stream to its end; none when it did not reach one.
async fn listen(
    client: &ModelClient,
    model: &ResolvedModel,
    sent: &SentKey,
    instructions: &str,
    request: String,
) -> Option<StreamEnd> {
    let failed = |e: &genai::Error| log_call_failed(&read_genai_error(e).text, sent);
    let request = prompt_cache::request(
        instructions,
        vec![ChatMessage::user(request)],
        Vec::new(),
        &[],
    );
    let mut stream = match client.stream(model, request, None).await {
        Ok(opened) => opened.stream,
        Err(StreamOpenError::Credentials(e)) => {
            tracing::warn!("An Agent model call could not start: {}", e.message());
            return None;
        }
        Err(StreamOpenError::Provider(e)) => {
            failed(&e);
            return None;
        }
    };
    let mut end = None;
    while let Some(event) = stream.next().await {
        match event {
            Ok(ChatStreamEvent::End(e)) => end = Some(e),
            Ok(_) => {}
            Err(e) => {
                failed(&e);
                return None;
            }
        }
    }
    if end.is_none() {
        log_call_failed("The stream ended before the answer did.", sent);
    }
    end
}
