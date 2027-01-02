//! Every toolkit's specs pinned against the web's (test only).
//!
//! `tests/fixtures/agent/tools.json` is recorded from the web by
//! `scripts/agent/capture_web_tools.py`: agno builds each web toolkit as a
//! web run does, and the file keeps what the model is sent for every tool
//! (name, description, JSON-schema arguments in agno's order), the surfaces
//! it is offered on, its toolkit and whether it needs the trader's approval.
//!
//! [`assert_toolkit`] checks one [`ToolGroup`] and the tools it builds
//! against that file, byte for byte. Every group in [`TOOLKITS`] is checked
//! by the test below, so a toolkit lane that adds its line to the registry
//! is pinned without writing anything else; a lane may also call it from its
//! own tests while the line is not in yet.

use crate::agent::contract::tool::{
    AgentTool, Capabilities, Capability, Surface, ToolCtx, ToolGroup, ToolSpec,
};
use crate::agent::tools::{specs, TOOLKITS};
use serde_json::Value;
use std::sync::{Arc, LazyLock};

const FIXTURE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/agent/tools.json"
));

static WEB: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(FIXTURE).expect("tools.json is JSON"));

/// The whole recorded fixture.
pub fn fixture() -> &'static Value {
    &WEB
}

/// Every toolkit of the capture, each as a later web commit recorded it
/// where one did, then those only a later commit has (`specs_ahead.json`).
fn toolkits() -> impl Iterator<Item = &'static Value> {
    let listed = |of: &'static Value| of["toolkits"].as_array().into_iter().flatten();
    let is_newer = move |old: &&Value| listed(specs::ahead()).any(|t| t["key"] == old["key"]);
    listed(fixture())
        .filter(move |old| !is_newer(old))
        .chain(listed(specs::ahead()))
}

/// The web's entry for toolkit `key` (`market`, `orders`).
pub fn toolkit(key: &str) -> &'static Value {
    toolkits()
        .find(|t| t["key"] == key)
        .unwrap_or_else(|| panic!("the web has no toolkit {:?}", key))
}

/// The tools the web offers on `surface`, in the order the model sees them.
fn tools_on(surface: Surface) -> Vec<&'static str> {
    let strings = |v: &'static Value| v.as_array().into_iter().flatten().filter_map(Value::as_str);
    let mut offered: Vec<&Value> = toolkits()
        .filter(|t| strings(&t["surfaces"]).any(|s| s == surface.as_str()))
        .collect();
    offered.sort_by_key(|t| (t["order"].as_u64(), t["key"].as_str()));
    offered
        .into_iter()
        .flat_map(|t| strings(&t["tools"]))
        .collect()
}

/// The web's entry for tool `name`.
pub fn tool(name: &str) -> &'static Value {
    fixture()["tools"]
        .as_array()
        .and_then(|all| all.iter().find(|t| t["name"] == name))
        .unwrap_or_else(|| panic!("the web has no tool {:?}", name))
}

/// Toolkit descriptions the web changed after the capture, as
/// `carried.json` lists them for tools: the toolkit, the web commit, and the
/// words it changed. An entry goes with the next capture that has it.
const CARRIED_TOOLKITS: [(&str, &str, &str, &str); 1] = [(
    "openscript_gen",
    "08a402652",
    "for the /trading editor",
    "for the /charts editor",
)];

/// What the web asks of a run as a capability and the toolkit answers here
/// while it builds its tools, from the bot's own skills: that one is on, or
/// that one is off.
const ASKED_WHILE_BUILDING: [&str; 2] = ["skills", "skills_off"];

/// The web's tools this version leaves out of a toolkit it has, with the
/// words of the toolkit's description that speak of them and what stands
/// there instead.
struct LeftOut {
    toolkit: &'static str,
    tools: &'static [&'static str],
    from: &'static str,
    to: &'static str,
}

/// `profile_update`: a bot's name and job are the trader's to change, in its
/// settings (`tools/memory.rs`).
const LEFT_OUT: [LeftOut; 1] = [LeftOut {
    toolkit: "memory",
    tools: &["profile_update"],
    from: "across chats, forget it on request, and change its own name when asked.",
    to: "across chats, and forget it on request.",
}];

/// The web's tools whose words and arguments are the desktop's own, each with
/// what it must still be: one that waits for the trader. `routine_code` saves
/// OpenScript with its chart here, and Python on the web
/// (`tools/routines/code.rs`).
const WORDED_HERE: [&str; 1] = ["routine_code"];

/// The web's tool that only a run with a connector that asks first is given.
/// The recorded toolkit `mcp` (`specs_ahead.json`: `list_mcp_tools`,
/// `call_mcp_tool`, `show_media` and this one) had such a connector and these
/// tests have none; `mcp::tests::action` holds where it is offered.
const WITH_A_CONNECTOR: &str = "request_mcp_action";

/// The web's description of toolkit `key`, with what is carried onto it.
fn toolkit_description(key: &str) -> String {
    let mut text = toolkit(key)["description"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    for (_, commit, from, to) in CARRIED_TOOLKITS.iter().filter(|c| c.0 == key) {
        assert_ne!(fixture()["web_commit"], *commit, "{key} is in the capture");
        assert_eq!(text.matches(from).count(), 1, "{key}: {from:?}");
        text = text.replacen(from, to, 1);
    }
    for left in LEFT_OUT.iter().filter(|l| l.toolkit == key) {
        assert_eq!(text.matches(left.from).count(), 1, "{key}: {:?}", left.from);
        text = text.replacen(left.from, left.to, 1);
    }
    text
}

fn capability_name(c: Capability) -> &'static str {
    match c {
        Capability::Trading => "trading_enabled",
        Capability::WebSearch => "web_search_enabled",
        Capability::Mcp => "mcp_enabled",
    }
}

const SURFACES: [Surface; 3] = [Surface::Chat, Surface::Chart, Surface::Voice];

/// One tool's spec equals the web's: name, description (with what
/// `carried.json` carries onto the capture, `specs::carry`), the arguments
/// as the model reads them (property order included) and the approval flag.
/// A tool recorded from a later web commit equals that recording.
pub fn assert_tool(spec: &ToolSpec) {
    let newer = specs::ahead()["tools"].get(spec.name);
    let web = newer.unwrap_or_else(|| tool(spec.name));
    let description = web["description"].as_str().unwrap_or_default();
    assert_eq!(
        spec.description.as_ref(),
        specs::desktop_words(
            spec.name,
            &match newer {
                Some(_) => description.to_string(),
                None => specs::carry(spec.name, description),
            }
        ),
        "description of {}",
        spec.name
    );
    let ours = serde_json::to_string(&spec.parameters).unwrap_or_default();
    let theirs = specs::desktop_arguments(spec.name, web["parameters"].clone());
    let theirs = serde_json::to_string(&theirs).unwrap_or_default();
    assert_eq!(ours, theirs, "arguments of {}", spec.name);
    assert_eq!(
        Some(spec.needs_approval),
        web["needs_approval"].as_bool(),
        "approval of {}",
        spec.name
    );
}

/// A toolkit and the tools it builds equal the web's: key, surfaces,
/// required capabilities, order, description, the tools in the web's order,
/// and each tool's spec ([`assert_tool`]).
pub fn assert_toolkit(group: &ToolGroup, ctx: &ToolCtx) {
    let web = toolkit(group.key);
    for s in SURFACES {
        let listed = web["surfaces"]
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v == s.as_str()));
        assert_eq!(
            group.surfaces.contains(s),
            listed,
            "{} on surface {}",
            group.key,
            s.as_str()
        );
    }
    let mut requires: Vec<&str> = group.requires.iter().map(|c| capability_name(*c)).collect();
    requires.sort_unstable();
    let web_requires: Vec<&str> = web["requires"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|asked| !ASKED_WHILE_BUILDING.contains(asked))
        .collect();
    assert_eq!(requires, web_requires, "capabilities of {}", group.key);
    assert_eq!(
        Some(u64::from(group.order)),
        web["order"].as_u64(),
        "order of {}",
        group.key
    );
    assert_eq!(
        group.description,
        toolkit_description(group.key),
        "description of toolkit {}",
        group.key
    );
    let tools: Vec<Arc<dyn AgentTool>> = (group.build)(ctx);
    let names: Vec<&str> = tools.iter().map(|t| t.spec().name).collect();
    let left_out: Vec<&str> = LEFT_OUT
        .iter()
        .filter(|l| l.toolkit == group.key)
        .flat_map(|l| l.tools.iter().copied())
        .collect();
    let web_names: Vec<&str> = web["tools"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    for tool in &left_out {
        assert!(web_names.contains(tool), "{} is not the web's", tool);
    }
    let web_names: Vec<&str> = web_names
        .into_iter()
        .filter(|name| !left_out.contains(name) && *name != WITH_A_CONNECTOR)
        .collect();
    assert_eq!(names, web_names, "tools of {}", group.key);
    for t in &tools {
        match WORDED_HERE.contains(&t.spec().name) {
            true => assert!(t.spec().needs_approval, "{} waits", t.spec().name),
            false => assert_tool(t.spec()),
        }
    }
}

/// Every capability on, so every group's surface alone decides.
pub fn all_capabilities() -> Capabilities {
    Capabilities {
        trading_enabled: true,
        web_search_enabled: true,
        mcp_enabled: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::mcp::testing as mcp;
    use crate::agent::skills::{run::RunSkills, shipped};
    use crate::agent::switches::Switch;
    use crate::agent::tools::{bot_setup, build_tools, testing};
    use std::collections::BTreeSet;

    /// The toolkits the web does not have.
    const OURS: &[&str] = &[bot_setup::GROUP.key];

    #[test]
    fn the_fixture_holds_every_web_tool() {
        let f = fixture();
        assert_eq!(f["toolkits"].as_array().map(Vec::len), Some(18));
        assert_eq!(f["tools"].as_array().map(Vec::len), Some(64));
        assert_eq!(f["surfaces"]["chat"].as_array().map(Vec::len), Some(54));
        assert_eq!(f["surfaces"]["chart"].as_array().map(Vec::len), Some(59));
        assert_eq!(f["surfaces"]["voice"].as_array().map(Vec::len), Some(46));
        assert_eq!(f["approval"].as_array().map(Vec::len), Some(10));
    }

    /// Each registered toolkit equals the web's, and on every surface the
    /// registered tools come in the web's order.
    #[tokio::test]
    async fn every_registered_toolkit_matches_the_web() {
        let t =
            crate::state::testing::build(crate::brokers::BrokerRegistry::new(), chrono::Utc::now());
        // The capture has no connector: with one on, its tools' descriptions
        // name it (`mcp::tests::toolkit` holds those words).
        mcp::install(
            t.ctx.agent.mcp(),
            Vec::new(),
            &Arc::default(),
            &Arc::default(),
        );
        // One skill on and one off, so both toolkits of skills are there.
        let ctx_on = |surface| {
            let mut ctx = testing::ctx(t.ctx.clone(), surface, all_capabilities());
            // The card that names a switch is offered while one is off.
            ctx.switches_off = vec![Switch::Connectors];
            ctx.scope.skills = RunSkills::of(shipped(), &["openscript".into()], surface);
            ctx
        };
        for group in TOOLKITS.iter().filter(|g| !OURS.contains(&g.key)) {
            let surface = SURFACES
                .into_iter()
                .find(|s| group.surfaces.contains(*s))
                .unwrap_or(Surface::Chat);
            assert_toolkit(group, &ctx_on(surface));
        }
        for surface in SURFACES {
            let ctx = ctx_on(surface);
            let ours: Vec<&str> = build_tools(TOOLKITS, &ctx)
                .iter()
                .map(|t| t.spec().name)
                .collect();
            let web: Vec<&str> = tools_on(surface)
                .into_iter()
                .filter(|n| ours.contains(n))
                .collect();
            assert_eq!(ours, web, "tools on surface {}", surface.as_str());
        }
    }

    /// SECURITY: what the trader says yes to stands on a card made for it. The
    /// page is held to the same list (`approvalCards.test.ts`), so a tool that
    /// learns to ask, or a new one, cannot be drawn as an order by mistake.
    #[tokio::test]
    async fn every_tool_that_asks_is_on_the_list_of_cards() {
        let cards = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/agent/approval_cards.json"
        ));
        let cards: Value = serde_json::from_str(cards).unwrap();
        let listed: BTreeSet<&str> = cards
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(_, tools)| tools.as_array())
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let t =
            crate::state::testing::build(crate::brokers::BrokerRegistry::new(), chrono::Utc::now());
        // One the trader added: any tool of it may ask.
        let mut acme = mcp::spec("acme");
        acme.added = true;
        mcp::install(
            t.ctx.agent.mcp(),
            vec![acme],
            &Arc::default(),
            &Arc::default(),
        );
        let mut asking = BTreeSet::new();
        for surface in SURFACES {
            let ctx = testing::ctx(t.ctx.clone(), surface, all_capabilities());
            let tools = build_tools(TOOLKITS, &ctx);
            let asks: Vec<&str> = tools
                .iter()
                .filter(|tool| tool.spec().needs_approval || tool.may_ask())
                .map(|tool| tool.spec().name)
                .collect();
            // Nobody reads code out before a spoken yes.
            let code = asks.contains(&"routine_code");
            assert_eq!(code, surface != Surface::Voice, "{}", surface.as_str());
            asking.extend(asks);
        }
        assert_eq!(asking, listed);
    }

    #[test]
    fn a_drifted_spec_is_caught() {
        let web = tool("get_open_position");
        let mut spec = ToolSpec {
            name: "get_open_position",
            description: web["description"]
                .as_str()
                .unwrap_or_default()
                .to_string()
                .into(),
            parameters: web["parameters"].clone(),
            needs_approval: false,
        };
        assert_tool(&spec);
        spec.description = "Fetch one position.".into();
        assert!(std::panic::catch_unwind(|| assert_tool(&spec)).is_err());
    }
}
