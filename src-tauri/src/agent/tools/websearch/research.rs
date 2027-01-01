//! `web_research`: a written answer with the sources behind it, from
//! Perplexity or Exa. The configured search provider is asked first when it
//! is one of them, and the other one that holds a key when the first fails.

use super::args::constrained;
use super::{blocked, busy, failure, json_text, keyed_in_order, mark_used, WebTool};
use crate::agent::contract::tool::{ToolCtx, ToolOutcome};
use crate::agent::prompts::untrusted::wrap_web_result;
use crate::agent::websearch::payloads::{Answer, NotOk};
use crate::agent::websearch::providers::{self, Outcome};
use crate::agent::websearch::settings::Config;
use crate::agent::websearch::{exa, label, EXA, PERPLEXITY, RESEARCH_PROVIDERS};
use crate::security::Secret;
use serde_json::{Map, Value};

const NO_RESEARCH_KEY: &str = "No Exa or Perplexity key is stored in the agent settings, so cited research is unavailable. Use web_search instead, which needs no key, and tell the operator they can add either key in the agent settings.";

/// What the providers of one question came to.
#[derive(Default)]
struct Research {
    /// The answer, or the last failure.
    outcome: Outcome,
    /// What the calls cost together, or `None` when no provider said: a call
    /// that failed is on the bill too (`_total_cost`).
    cost: Option<f64>,
    notices: Vec<String>,
}

impl WebTool {
    /// `web_research`.
    pub(super) async fn research(&self, ctx: &ToolCtx, args: &Map<String, Value>) -> ToolOutcome {
        let q = match constrained(
            args,
            "question",
            &self.shared.operator_message(),
            &self.shared.operator_history,
        ) {
            Ok(q) => q,
            Err(refused) => return refused,
        };
        if q.blocked() {
            return blocked("web_research");
        }
        let config = self.shared.budget.config(&ctx.app).await;
        let chain = keyed_in_order(&ctx.app, RESEARCH_PROVIDERS, config.provider).await;
        if chain.is_empty() {
            tracing::info!("Web research refused before dispatch: no research provider has a key");
            return ToolOutcome::json_ordered(&NotOk::new("not_configured", NO_RESEARCH_KEY));
        }
        if let Some(refusal) = self.shared.budget.refusal(&ctx.app).await {
            tracing::info!("Web research refused before dispatch: {}", refusal.error);
            return ToolOutcome::json_ordered(&refusal);
        }
        let asked = self.ask_in_turn(ctx, &config, &chain, &q.text).await;
        let o = &asked.outcome;
        if o.busy {
            return busy(o, &asked.notices);
        }
        self.log(
            "web_research",
            o.provider,
            &q,
            o.citations.len(),
            config.max_calls_per_turn,
        );
        if !o.ok {
            let p = NotOk::new("provider_failed", o.error.clone())
                .by(o.provider)
                .with_cost(asked.cost)
                .with_notices(&asked.notices);
            return failure(o.provider, &p);
        }
        self.shared.budget.record(&ctx.app).await;
        for source in &o.citations {
            self.shared.run.cite(&source.url);
        }
        let payload = Answer {
            ok: true,
            provider: o.provider,
            model: (o.provider == PERPLEXITY).then_some(config.perplexity_model.as_str()),
            question_sent: &q.text,
            question_source: q.decision.as_str(),
            answer: &o.answer,
            citation_count: o.citations.len(),
            citations: &o.citations,
            cost_usd: asked.cost,
            notices: &asked.notices,
        };
        ToolOutcome::Ok(wrap_web_result(
            o.provider,
            &json_text(&payload),
            &[("kind", Some("synthesised_answer"))],
        ))
    }

    /// Put the question to each provider of `chain` until one answers or
    /// its gate is busy, which is the answer. Every request that went out
    /// and failed counts against the turn, and a second provider is a second
    /// paid request, so the budget is asked again before it.
    async fn ask_in_turn(
        &self,
        ctx: &ToolCtx,
        config: &Config,
        chain: &[(&'static str, Secret)],
        question: &str,
    ) -> Research {
        let mut asked = Research::default();
        for (index, &(name, ref key)) in chain.iter().enumerate() {
            if index > 0 {
                if self.shared.budget.refusal(&ctx.app).await.is_some() {
                    tracing::info!("Web research stopped at the turn's budget");
                    asked.notices.push(format!(
                        "{} was not tried because this turn's web calls are used.",
                        label(name)
                    ));
                    break;
                }
                asked.notices.push(format!(
                    "{} {} was tried instead.",
                    asked.outcome.error,
                    label(name)
                ));
            }
            asked.outcome = self.ask(config, name, question, key).await;
            mark_used(&ctx.app, &asked.outcome).await;
            asked.cost = match (asked.cost, asked.outcome.cost_usd) {
                (Some(before), Some(now)) => Some(before + now),
                (before, now) => before.or(now),
            };
            if asked.outcome.ok || asked.outcome.busy {
                break;
            }
            self.shared.budget.record_attempt();
        }
        asked
    }

    /// Put the question to one of [`RESEARCH_PROVIDERS`] (`_ask`).
    async fn ask(
        &self,
        config: &Config,
        provider: &'static str,
        question: &str,
        key: &Secret,
    ) -> Outcome {
        let net = &self.shared.net;
        if provider == EXA {
            return exa::research(net, question, key).await;
        }
        providers::perplexity(net, question, &config.perplexity_model, key).await
    }
}
