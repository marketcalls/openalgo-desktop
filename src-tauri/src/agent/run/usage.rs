//! Tokens, cost and time to first token for one turn (the web's `_Totals`
//! and `EventTranslator._usage_frame`).
//!
//! Every usage frame carries the turn's running total, so the client keeps
//! the latest. A frame of zeros is never sent (several providers report no
//! usage on a stream, and zeros would read as a free turn), nor one that
//! says nothing new. Cost is arithmetic on the model's price table; a plan
//! turn has no cost and says `subscription`.

use crate::agent::contract::frames::{Billing, Frame, Usage};
use crate::agent::contract::model::ResolvedModel;
use std::time::Instant;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Totals {
    pub input: u64,
    pub output: u64,
    pub total: u64,
    pub cached: u64,
    pub reasoning: u64,
}

impl Totals {
    /// One model call's usage as genai reports it.
    pub fn from_genai(u: &genai::chat::Usage) -> Totals {
        let n = |v: Option<i32>| v.map(|x| x.max(0) as u64).unwrap_or(0);
        Totals {
            input: n(u.prompt_tokens),
            output: n(u.completion_tokens),
            total: n(u.total_tokens),
            cached: n(u
                .prompt_tokens_details
                .as_ref()
                .and_then(|d| d.cached_tokens)),
            reasoning: n(u
                .completion_tokens_details
                .as_ref()
                .and_then(|d| d.reasoning_tokens)),
        }
    }

    fn add(&mut self, o: Totals) {
        self.input += o.input;
        self.output += o.output;
        self.total += o.total;
        self.cached += o.cached;
        self.reasoning += o.reasoning;
    }

    fn is_empty(&self) -> bool {
        *self == Totals::default()
    }
}

/// The turn's meter.
pub struct UsageMeter {
    totals: Totals,
    /// What the last call that said what it read holds of the chat.
    context: Option<u64>,
    last: Option<Totals>,
    began: Instant,
    ttft_ms: Option<f64>,
    model: String,
    billing: Billing,
}

impl UsageMeter {
    pub fn new(model: &ResolvedModel) -> UsageMeter {
        UsageMeter {
            totals: Totals::default(),
            context: None,
            last: None,
            began: Instant::now(),
            ttft_ms: None,
            model: model.catalog_id.clone(),
            billing: model.pricing.billing(),
        }
    }

    /// The first character the trader could see (prose or reasoning):
    /// measured from the start of the run, tool calls before it included.
    pub fn first_output(&mut self) {
        if self.ttft_ms.is_none() {
            self.ttft_ms = Some(self.began.elapsed().as_secs_f64() * 1000.0);
        }
    }

    /// Add one model call and answer the frame to send, if any.
    pub fn record(&mut self, call: Totals, model: &ResolvedModel) -> Option<Frame> {
        self.totals.add(call);
        if call.input > 0 {
            self.context = Some(call.input.saturating_add(call.output));
        }
        self.frame(model, model.context_window)
    }

    /// Add what an AI engine says an answer used; the frame to send, if any.
    /// It counts several requests in one, so what the last one held of the
    /// chat is its own word.
    #[cfg(feature = "desktop")]
    pub fn record_engine(
        &mut self,
        used: crate::agent::engines::protocol::Used,
        model: &ResolvedModel,
    ) -> Option<Frame> {
        self.totals.add(used.tokens);
        self.context = used.context.or(self.context);
        self.frame(model, used.window)
    }

    fn frame(&mut self, model: &ResolvedModel, window: Option<u32>) -> Option<Frame> {
        if self.totals.is_empty() || self.last == Some(self.totals) {
            return None;
        }
        self.last = Some(self.totals);
        let t = self.totals;
        Some(Frame::Usage(Usage {
            input_tokens: t.input,
            output_tokens: t.output,
            total_tokens: t.total,
            cached_tokens: t.cached,
            reasoning_tokens: t.reasoning,
            cost_usd: model.pricing.cost(t.input, t.output, t.cached),
            billing: self.billing,
            model: Some(self.model.clone()),
            ttft_ms: self.ttft_ms,
            context_tokens: self.context,
            context_window: window,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::contract::model::{ModelCapabilities, NoCredentials, Prices, Pricing};
    use std::sync::Arc;

    pub(crate) fn model(pricing: Pricing) -> ResolvedModel {
        ResolvedModel {
            id: 1,
            provider_kind: "openai".into(),
            model_name: "gpt-x".into(),
            display_name: "GPT X".into(),
            catalog_id: "openai/gpt-x".into(),
            adapter: genai::adapter::AdapterKind::OpenAI,
            endpoint: "http://127.0.0.1:9/v1/".into(),
            credentials: Arc::new(NoCredentials),
            capabilities: ModelCapabilities::default(),
            context_window: None,
            pricing,
        }
    }

    #[test]
    fn frames_carry_the_running_total_and_never_zeros_or_repeats() {
        let m = model(Pricing::Metered(Some(Prices {
            input: Some(1.0),
            output: Some(2.0),
            cache_read: None,
        })));
        let mut meter = UsageMeter::new(&m);
        assert!(meter.record(Totals::default(), &m).is_none());
        let one = Totals {
            input: 10,
            output: 1,
            total: 11,
            ..Default::default()
        };
        let Some(Frame::Usage(u)) = meter.record(one, &m) else {
            panic!()
        };
        assert_eq!(
            (u.input_tokens, u.cost_usd, u.billing),
            (10, Some(12.0), Billing::Metered)
        );
        let Some(Frame::Usage(u)) = meter.record(one, &m) else {
            panic!()
        };
        assert_eq!(u.input_tokens, 20);
        assert!(meter.record(Totals::default(), &m).is_none(), "nothing new");
    }

    /// The web's `test_the_last_model_call_is_what_the_context_holds` and
    /// `test_a_model_the_catalog_does_not_know_has_no_window`.
    #[test]
    fn the_last_call_says_how_full_the_context_is() {
        let mut m = model(Pricing::Metered(None));
        m.context_window = Some(128_000);
        let mut meter = UsageMeter::new(&m);
        let mut read = |input, output, m: &ResolvedModel| {
            let call = Totals {
                input,
                output,
                ..Default::default()
            };
            let Some(Frame::Usage(u)) = meter.record(call, m) else {
                panic!("no frame")
            };
            (u.input_tokens, u.context_tokens, u.context_window)
        };
        assert_eq!(read(900, 40, &m), (900, Some(940), Some(128_000)));
        assert_eq!(
            read(1_000, 60, &m),
            (1_900, Some(1_060), Some(128_000)),
            "the last call, not the turn's total"
        );
        assert_eq!(
            read(0, 5, &m),
            (1_900, Some(1_060), Some(128_000)),
            "a call that does not say what it read changes nothing"
        );
        m.context_window = None;
        assert_eq!(read(10, 1, &m), (1_910, Some(11), None));
    }

    #[test]
    fn a_plan_turn_reports_tokens_and_no_cost() {
        let m = model(Pricing::Subscription);
        let mut meter = UsageMeter::new(&m);
        let Some(Frame::Usage(u)) = meter.record(
            Totals {
                input: 5,
                ..Default::default()
            },
            &m,
        ) else {
            panic!()
        };
        assert_eq!((u.cost_usd, u.billing), (None, Billing::Subscription));
    }
}
