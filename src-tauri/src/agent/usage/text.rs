//! A week's usage as plain text a chat app or an answer can show (the web's
//! `usage_report.report_text`).

use super::report::{self, Figures, Week};
use crate::agent::tools::numbers::grouped;
use crate::state::AppState;
use chrono::NaiveDate;
use std::sync::Arc;

/// Most bots it lists.
const MOST_BOTS: usize = 10;

/// The report of the week `weeks_ago` weeks back; why there is none when it
/// cannot be read.
pub async fn of_week(app: &Arc<AppState>, weeks_ago: u32) -> Result<String, &'static str> {
    let now = app.now();
    let read = app.blocking(move |c| report::week(&*c.sqlite.conn()?, weeks_ago, now));
    read.await.map(|week| text(&week)).map_err(|e| {
        tracing::error!("The Agent's usage could not be read: {}", e);
        report::UNREADABLE
    })
}

/// Dollars as the page writes them: four places under a dollar, so an answer
/// that cost less than a cent never reads `$0.00`.
fn cost(usd: f64) -> String {
    match usd {
        0.0 => "$0.00".into(),
        usd if usd >= 1.0 => format!("${usd:.2}"),
        usd => format!("${usd:.4}"),
    }
}

fn count(n: i64) -> String {
    grouped(&n.to_string())
}

fn runs(n: i64) -> String {
    match n {
        1 => "1 run".into(),
        n => format!("{} runs", count(n)),
    }
}

/// What a line's tokens were paid with. A plan's have no cost per token, which
/// is not the same as free.
fn spend(f: &Figures) -> Vec<String> {
    if f.billed_tokens == 0 {
        let plan = (f.plan_tokens > 0).then(|| "on your plan".to_string());
        return plan.into_iter().collect();
    }
    let known = f.cost_usd > 0.0 || f.unpriced == 0;
    let mut parts = vec![if known {
        cost(f.cost_usd)
    } else {
        "price unknown".into()
    }];
    if f.plan_tokens > 0 {
        parts.push(format!("{} on your plan", count(f.plan_tokens)));
    }
    parts
}

/// `name: 1,200 tokens`, what it was paid with, and `more`.
fn line(name: &str, f: &Figures, more: Option<String>) -> String {
    let mut parts = vec![format!("{}: {} tokens", name, count(f.tokens))];
    parts.extend(spend(f));
    parts.extend(more);
    parts.join(", ")
}

/// What was used, in all, by source and by bot.
fn used(week: &Week) -> Vec<String> {
    let total = &week.total;
    let mut lines = vec![format!(
        "Total: {} tokens in {}. API spend: {}.",
        count(total.tokens),
        runs(total.runs),
        cost(total.cost_usd)
    )];
    if total.plan_tokens > 0 {
        let plan = count(total.plan_tokens);
        lines.push(format!(
            "On your plan: {plan} tokens, with no per-token cost."
        ));
    }
    match total.unpriced {
        0 => {}
        1 => lines.push(
            "One answer used a model with no published price, so its cost is not counted.".into(),
        ),
        n => lines.push(format!(
            "{} answers used models with no published price, so their cost is not counted.",
            count(n)
        )),
    }
    lines.extend([String::new(), "By source".into()]);
    let sources = week.sources.iter().filter(|s| s.figures.tokens > 0);
    lines.extend(sources.map(|s| line(s.label, &s.figures, None)));
    lines.extend([String::new(), "By bot".into()]);
    let bots = week.bots.iter().take(MOST_BOTS);
    lines.extend(bots.map(|b| line(&b.name, &b.figures, Some(runs(b.figures.runs)))));
    match week.bots.len().saturating_sub(MOST_BOTS) {
        0 => {}
        1 => lines.push("And 1 more bot.".into()),
        more => lines.push(format!("And {more} more bots.")),
    }
    lines
}

pub(super) fn text(week: &Week) -> String {
    let mut lines = vec![format!("Agent usage, {} (IST)", week.label), String::new()];
    if week.total.tokens == 0 {
        lines.push("No agent usage.".into());
    } else {
        lines.extend(used(week));
    }
    let first = format!("{}-01", week.month.month);
    let month = NaiveDate::parse_from_str(&first, "%Y-%m-%d")
        .map_or(week.month.month.clone(), |day| day.format("%B").to_string());
    lines.extend([
        String::new(),
        format!("{month} so far: {} API spend.", cost(week.month.spent_usd)),
    ]);
    lines.join("\n")
}
