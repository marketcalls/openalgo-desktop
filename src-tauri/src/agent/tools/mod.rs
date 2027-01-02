//! The Agent's tool registry (the web's `services/agent/tools/__init__.py`).
//!
//! [`TOOLKITS`] has one line per toolkit, each a [`ToolGroup`] naming its
//! surfaces, the capabilities it needs and its order. [`build_tools`] is
//! evaluated for every run against that run's surface and capabilities, so
//! a run without trading never sees an order tool in its schema at all, on
//! any surface. Selection never reads anything the model can influence.
//!
//! Adding a toolkit is one file under this folder plus one line below.
//! Each toolkit's tools reach OpenAlgo through [`service`] and take their
//! specs from [`specs`] (the web's wording, captured); every registered
//! toolkit is pinned against the web by `spec_contract`.
//!
//! Python strategy generation (`strategy_gen`) is not in this version
//! (maintainer, 2026-10-27). Every toolkit of the conversation page is beside
//! the chart too, as on the web (openalgo#2750).

pub mod account;
pub mod answer;
pub mod ask;
pub mod backtest;
pub mod bot_setup;
pub mod candles_card;
pub mod chart;
pub mod check_back;
pub mod directory;
pub mod flow_gen;
pub mod indicators;
pub mod instrument;
pub mod live;
pub mod market;
pub mod mcp;
pub mod memory;
pub mod near_month;
pub mod numbers;
pub mod openscript_gen;
pub mod openui;
pub mod option_viz;
pub mod options;
pub mod options_common;
pub mod order_vocab;
pub mod orders;
pub mod phrases;
pub mod price_reference;
pub mod routines;
pub mod save_card;
pub mod sdk_guide;
pub mod service;
pub mod settings_card;
pub mod show_data;
pub mod skill_card;
pub mod skills;
pub mod snapshot_cards;
#[cfg(test)]
pub(crate) mod spec_contract;
pub mod specs;
pub mod symbols;
#[cfg(test)]
pub(crate) mod testkit;
pub mod trading_sessions;
pub mod usage;
pub mod values;
pub mod viz;
pub mod watch;
pub mod websearch;

use crate::agent::contract::tool::{AgentTool, ToolCtx, ToolGroup};
use std::collections::HashSet;
use std::sync::Arc;

/// Every toolkit, one line each (`order` decides the model's order).
pub const TOOLKITS: &[ToolGroup] = &[
    chart::GROUP,
    market::GROUP,
    symbols::GROUP,
    indicators::GROUP,
    account::GROUP,
    options::GROUP,
    instrument::GROUP,
    live::GROUP,
    option_viz::GROUP,
    viz::GROUP,
    openui::GROUP,
    // Order 45, every surface.
    show_data::GROUP,
    // Order 48, chat and chart.
    ask::GROUP,
    // Order 50, every surface, requires Trading.
    orders::GROUP,
    // Order 57, chat and chart.
    sdk_guide::GROUP,
    // Order 58, chat and chart, with a skill on for the bot.
    skills::GROUP,
    // Order 59, chat and chart, with one that is off.
    skill_card::GROUP,
    // Order 62, chat and chart, with the Backtesting skill on for the bot.
    backtest::GROUP,
    // Order 65, chat and chart.
    openscript_gen::GROUP,
    // Order 70, chat and chart.
    flow_gen::GROUP,
    // Order 75, chat and chart.
    memory::GROUP,
    // Order 76, chat and chart.
    check_back::GROUP,
    // Order 77, chat and chart.
    routines::GROUP,
    // Order 78, chat and chart.
    watch::GROUP,
    // Order 79, chat and chart.
    usage::GROUP,
    // Order 80, every surface, requires WebSearch.
    websearch::GROUP,
    // Order 85, every surface, requires Mcp.
    mcp::GROUP,
    // Order 90, chat and chart, only while a switch is off.
    settings_card::GROUP,
    // Order 92, chat, only while a new bot sets itself up; not the web's.
    bot_setup::GROUP,
];

/// The groups a run is offered, what its bot may use among them, ordered by
/// `order` then `key`.
pub fn select<'a>(groups: &'a [ToolGroup], ctx: &ToolCtx) -> Vec<&'a ToolGroup> {
    let mut selected: Vec<&ToolGroup> = groups
        .iter()
        .filter(|g| g.matches(ctx.surface, &ctx.caps) && ctx.scope.may_use(g.key))
        .collect();
    selected.sort_by(|a, b| a.order.cmp(&b.order).then(a.key.cmp(b.key)));
    selected
}

/// Build the tools one run may use from `groups` (the app passes
/// [`TOOLKITS`]). A name already taken by an earlier tool is a programming
/// error: it is logged and the later tool skipped, so one name never means
/// two tools. A run that can draw a view is given its guide last, as on the
/// web.
pub fn build_tools(groups: &[ToolGroup], ctx: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    let mut names: HashSet<&'static str> = HashSet::new();
    let mut tools: Vec<Arc<dyn AgentTool>> = Vec::new();
    for group in select(groups, ctx) {
        for tool in (group.build)(ctx) {
            let name = tool.spec().name;
            if names.insert(name) {
                tools.push(tool);
            } else {
                tracing::error!(
                    "Agent tool {} of toolkit {} repeats a name already offered; skipped",
                    name,
                    group.key
                );
            }
        }
    }
    tools.extend(openui::guide::beside(&tools));
    tracing::debug!(
        "Agent tools for surface={} trading={} web_search={} mcp={}: {}",
        ctx.surface.as_str(),
        ctx.caps.trading_enabled,
        ctx.caps.web_search_enabled,
        ctx.caps.mcp_enabled,
        tools.len()
    );
    tools
}

#[cfg(test)]
pub(crate) mod testing {
    //! A context and stand-in tools for registry and run tests.
    use crate::agent::contract::tool::{
        AgentTool, Capabilities, Surface, ToolCtx, ToolOutcome, ToolSpec,
    };
    use crate::agent::contract::viz::VizSink;
    use crate::agent::data::results::TurnResults;
    use crate::security::Secret;
    use crate::state::AppState;
    use async_trait::async_trait;
    use serde_json::{json, Map, Value};
    use std::sync::Arc;
    use tokio_util::sync::CancellationToken;

    pub fn ctx(app: Arc<AppState>, surface: Surface, caps: Capabilities) -> ToolCtx {
        ToolCtx {
            approved_at: app.now(),
            app,
            surface,
            conversation_id: Some(1),
            run_id: "run-1".into(),
            session_id: "session-1".into(),
            user_id: "trader".into(),
            api_key: Secret::new("test-key"),
            caps,
            scope: Default::default(),
            switches_off: Vec::new(),
            analyzer_mode: false,
            operator_message: Default::default(),
            operator_history: String::new(),
            chart_context: None,
            viz: VizSink::new(),
            results: TurnResults::tagged("kqd".into()),
            pages: Default::default(),
            outside: Default::default(),
            unattended: None,
            chat_app: false,
            among_others: false,
            cancel: CancellationToken::new(),
        }
    }

    /// A tool that answers with its own name and the arguments it got.
    pub struct Echo(pub ToolSpec);

    impl Echo {
        pub fn named(name: &'static str, approval: bool) -> Arc<dyn AgentTool> {
            Arc::new(Echo(ToolSpec {
                name,
                description: format!("Echo {}.", name).into(),
                parameters: json!({"type": "object", "properties": {}, "required": []}),
                needs_approval: approval,
            }))
        }
    }

    #[async_trait]
    impl AgentTool for Echo {
        fn spec(&self) -> &ToolSpec {
            &self.0
        }
        async fn call(&self, _ctx: &ToolCtx, args: Map<String, Value>) -> ToolOutcome {
            ToolOutcome::json(&json!({"tool": self.0.name, "args": args}))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{ctx, Echo};
    use super::*;
    use crate::agent::contract::tool::{Capabilities, Capability, Surface, Surfaces};

    fn market(_: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
        vec![Echo::named("get_quote", false)]
    }
    fn orders(_: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
        vec![Echo::named("place_order", true)]
    }
    fn chart(_: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
        vec![
            Echo::named("draw_level", false),
            Echo::named("get_quote", false),
        ]
    }

    const GROUPS: &[ToolGroup] = &[
        ToolGroup {
            key: "orders",
            surfaces: Surfaces::ALL,
            requires: &[Capability::Trading],
            order: 50,
            description: "",
            build: orders,
        },
        ToolGroup {
            key: "market",
            surfaces: Surfaces::ALL,
            requires: &[],
            order: 10,
            description: "",
            build: market,
        },
        ToolGroup {
            key: "chart",
            surfaces: Surfaces::CHART_ONLY,
            requires: &[],
            order: 5,
            description: "",
            build: chart,
        },
    ];

    fn names(tools: &[Arc<dyn AgentTool>]) -> Vec<&'static str> {
        tools.iter().map(|t| t.spec().name).collect()
    }

    #[tokio::test]
    async fn a_run_sees_only_its_surface_and_capabilities_in_order() {
        let t =
            crate::state::testing::build(crate::brokers::BrokerRegistry::new(), chrono::Utc::now());
        let off = Capabilities::default();
        let on = Capabilities {
            trading_enabled: true,
            ..Default::default()
        };
        let chat = build_tools(GROUPS, &ctx(t.ctx.clone(), Surface::Chat, off));
        assert_eq!(names(&chat), ["get_quote"]);
        let chat_trading = build_tools(GROUPS, &ctx(t.ctx.clone(), Surface::Chat, on));
        assert_eq!(names(&chat_trading), ["get_quote", "place_order"]);
        // The chart group comes first and its repeated name is skipped.
        let panel = build_tools(GROUPS, &ctx(t.ctx.clone(), Surface::Chart, on));
        assert_eq!(names(&panel), ["draw_level", "get_quote", "place_order"]);
    }

    #[test]
    fn the_registry_has_unique_keys() {
        let mut keys = HashSet::new();
        for g in TOOLKITS {
            assert!(keys.insert(g.key), "toolkit {} listed twice", g.key);
        }
    }
}
