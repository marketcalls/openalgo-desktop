//! What a chat begun beside the chart is told when it goes on where there is
//! no chart (the web's `CHART_AWAY_SECTION`, openalgo#2750).

use super::PromptSection;

/// On the Agent page such a chat has the tools of any chat there, and the
/// chart's are not among them; the model read earlier answers that used them.
pub fn section() -> PromptSection {
    const BODY: &str = "\
This chat was opened beside the chart on the Charts page. Here on the Agent
page there is no chart, and the chart tools are not offered. When a question
needs the chart, say so in one line and suggest asking it in the agent panel on
/charts.";
    PromptSection::new("chart_away", "THE CHART", BODY, 71)
}
