//! `indicator_help`: how OpenScript's functions are called (the web's reads
//! `openalgo.ta`'s own signatures). The list is what the compiler this app ships
//! says of its library, written out by `scripts/agent/openscript-functions.mjs`;
//! a test in the page's own suite fails when the two differ.

use super::HELP_TOOL;
use crate::agent::contract::tool::{AgentTool, ToolCtx, ToolOutcome, ToolSpec};
use crate::agent::prompts::untrusted::wrap_tool_result;
use crate::agent::tools::values::truthy_text;
use crate::agent::tools::viz::indicators::get_close_matches;
use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::sync::LazyLock;

/// Names answered at once, and the similar ones offered for one that is none.
const MOST_NAMES: usize = 12;
const MOST_SIMILAR: usize = 6;

/// Said of a function that answers several values, which models take apart as
/// other languages do.
const SEVERAL: &str = "Read the values by place: a = name(...), then a[0], a[1]. [x, y] = name(...) does not compile.";

/// One function, or one value such as `close`.
#[derive(Debug, Deserialize)]
struct Function {
    name: String,
    calls: Vec<String>,
    answers: String,
    warmup: String,
}

static FUNCTIONS: LazyLock<Vec<Function>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("functions.json")).unwrap_or_else(|e| {
        tracing::error!("The list of OpenScript functions could not be read: {}", e);
        Vec::new()
    })
});

impl Function {
    fn told(&self) -> String {
        let mut text = self.calls.join("\n");
        for (what, said) in [("", &self.answers), ("Warmup: ", &self.warmup)] {
            if !said.is_empty() {
                text.push_str(&format!("\n{}{}", what, said));
            }
        }
        if self.answers.starts_with("`[") {
            text.push_str(&format!("\n{}", SEVERAL));
        }
        text
    }
}

fn similar(name: &str) -> Vec<&'static str> {
    let all: Vec<&str> = FUNCTIONS.iter().map(|one| one.name.as_str()).collect();
    get_close_matches(name, &all, MOST_SIMILAR, 0.5)
}

/// What the tool answers for `names`, comma separated.
pub(super) fn help(names: &str) -> String {
    let wanted: Vec<&str> = names
        .split(',')
        .map(|name| name.trim().trim_end_matches("()"))
        .filter(|name| !name.is_empty())
        .take(MOST_NAMES)
        .collect();
    if wanted.is_empty() {
        let all: Vec<&str> = FUNCTIONS.iter().map(|one| one.name.as_str()).collect();
        return format!("OpenScript's functions and values: {}", all.join(", "));
    }
    let told = wanted
        .into_iter()
        .map(|name| match FUNCTIONS.iter().find(|one| one.name == name) {
            Some(function) => function.told(),
            None => {
                let near = similar(name);
                let near = if near.is_empty() {
                    "none".to_string()
                } else {
                    near.join(", ")
                };
                format!("{}: not found. Similar names: {}", name, near)
            }
        });
    told.collect::<Vec<_>>().join("\n\n")
}

pub(super) struct IndicatorHelp(ToolSpec);

impl IndicatorHelp {
    pub(super) fn new() -> Self {
        Self(ToolSpec {
            name: HELP_TOOL,
            description: "Show how OpenScript's indicators and functions are called: their arguments, what they return and the bar they first answer on.\n\nRead it before writing one you are not sure of. It is what the compiler itself says, so it is exact.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "names": {
                        "type": "string",
                        "description": "Names, comma separated, such as supertrend, ema. Empty lists every one."
                    }
                },
                "required": []
            }),
            needs_approval: false,
        })
    }
}

#[async_trait]
impl AgentTool for IndicatorHelp {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }

    async fn call(&self, _ctx: &ToolCtx, args: Map<String, Value>) -> ToolOutcome {
        let told = help(&truthy_text(args.get("names")));
        ToolOutcome::Ok(wrap_tool_result(HELP_TOOL, &told, &[]))
    }
}
