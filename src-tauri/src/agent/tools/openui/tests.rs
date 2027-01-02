//! Drawing a view: what goes to the page, what the model is told, and the
//! guide beside it (the web's `test/test_agent_openui_tool.py`; the check of
//! a program is tested in `agent::openui`).

use super::*;
use crate::agent::contract::tool::{Capabilities, Surface};
use crate::agent::contract::viz::VizSink;
use crate::agent::openui::UI_GUIDE_TOOL;
use crate::agent::tools::testing::ctx;
use crate::agent::tools::{build_tools, spec_contract, TOOLKITS};
use serde_json::json;

const VIEW: &str = "root = Col([title])\ntitle = Title(\"Funds\")";

fn app() -> Arc<crate::state::AppState> {
    crate::state::testing::build(crate::brokers::BrokerRegistry::new(), chrono::Utc::now()).ctx
}

fn run_on(surface: Surface) -> ToolCtx {
    ctx(app(), surface, Capabilities::default())
}

async fn rendered(markup: &str) -> (ToolOutcome, Vec<Frame>) {
    let run = run_on(Surface::Chat);
    let outcome = render(&run, Some(&json!(markup))).await;
    (outcome, run.viz.drain())
}

/// The program and the pages of the one view that was drawn, its id checked.
fn drawn(frames: Vec<Frame>) -> (String, Vec<String>) {
    let [Frame::Ui { delta, view, pages }] = frames.as_slice() else {
        panic!("expected one view, got {frames:?}")
    };
    assert_eq!(view.len(), 12, "{view}");
    let is_hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
    assert!(view.chars().all(is_hex), "{view}");
    (delta.clone(), pages.clone())
}

/// Q-626..Q-629: `render_ui` on every surface, its guide after every other
/// tool, and the guide only where there is a view to draw.
#[tokio::test]
async fn every_surface_draws_and_is_given_the_guide_last() {
    for surface in [Surface::Chat, Surface::Chart, Surface::Voice] {
        let run = run_on(surface);
        spec_contract::assert_toolkit(&GROUP, &run);
        let tools = build_tools(TOOLKITS, &run);
        let names: Vec<&str> = tools.iter().map(|t| t.spec().name).collect();
        assert!(names.contains(&TOOL), "{surface:?}: {names:?}");
        assert_eq!(names.last(), Some(&UI_GUIDE_TOOL), "{surface:?}");
        for tool in tools
            .iter()
            .filter(|t| [TOOL, UI_GUIDE_TOOL].contains(&t.spec().name))
        {
            spec_contract::assert_tool(tool.spec());
        }
    }
    let market = [crate::agent::tools::market::GROUP];
    let without = build_tools(&market, &run_on(Surface::Chat));
    assert!(without.iter().all(|t| t.spec().name != UI_GUIDE_TOOL));
}

/// Q-630: every rendering tool the chat prompt names is one the chat has.
#[tokio::test]
async fn every_tool_the_prompt_names_is_a_tool_the_chat_surface_has() {
    use crate::agent::prompts::{build_system_prompt, SystemPrompt};
    let prompt = build_system_prompt(&SystemPrompt {
        surface: Some(Surface::Chat),
        ..Default::default()
    });
    let tools = build_tools(TOOLKITS, &run_on(Surface::Chat));
    let offered: Vec<&str> = tools.iter().map(|t| t.spec().name).collect();
    for name in [
        TOOL,
        UI_GUIDE_TOOL,
        "plot_price_chart",
        "plot_open_interest",
        "plot_gamma_exposure",
        "plot_volatility_surface",
    ] {
        assert!(prompt.contains(name), "the prompt does not name {name}");
        assert!(offered.contains(&name), "{name} is not offered on chat");
    }
}

/// Q-638..Q-640: a program reaches the page whole, a fence around it
/// unwrapped, and is not read back to the model.
#[tokio::test]
async fn a_view_reaches_the_page_and_not_the_model() {
    let long = "word ".repeat(800);
    for markup in [
        VIEW.to_string(),
        format!("root = Col([t])\nt = Text(\"{long}\")"),
    ] {
        for sent in [markup.clone(), format!("```openui\n{markup}\n```")] {
            let (outcome, frames) = rendered(&sent).await;
            assert!(outcome.is_ok(), "{outcome:?}");
            assert_eq!(drawn(frames), (markup.clone(), Vec::new()));
            let said = outcome.text();
            assert!(said.starts_with("<tool_result"));
            assert!(said.contains("Rendered the view in the conversation."));
            assert!(!said.contains("Funds") && !said.contains("word word"));
        }
    }
}

/// Two calls of one answer are two views, each with its own id.
#[tokio::test]
async fn each_call_draws_a_view_of_its_own() {
    let run = run_on(Surface::Chat);
    for _ in 0..2 {
        assert!(render(&run, Some(&json!(VIEW))).await.is_ok());
    }
    let ids: Vec<String> = run
        .viz
        .drain()
        .into_iter()
        .map(|frame| match frame {
            Frame::Ui { view, .. } => view,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
}

#[tokio::test]
async fn a_name_that_is_not_shown_is_named() {
    let (outcome, _) = rendered(&format!("{VIEW}\nspare = Title(\"Spare\")")).await;
    let said = outcome.text();
    assert!(
        said.contains("spare were defined but not reachable from root, so they are not shown."),
        "{said}"
    );
}

/// The pages a view cites go with it; only ones this turn opened may be.
#[tokio::test]
async fn a_view_names_the_pages_this_turn_opened() {
    let page = "https://www.nseindia.com/a";
    let markup = format!("{VIEW}\n").replace("[title]", "[title, src]")
        + &format!("src = WebSources([{{url: \"{page}\", title: \"NSE\"}}])");
    let run = run_on(Surface::Chat);
    assert!(!render(&run, Some(&json!(markup))).await.is_ok());
    assert!(run.viz.drain().is_empty());
    run.pages.note(page);
    assert!(render(&run, Some(&json!(markup))).await.is_ok());
    assert_eq!(drawn(run.viz.drain()).1, [page]);
}

/// Q-641: what is refused is a correction naming `markup`, and nothing
/// reaches the page.
#[tokio::test]
async fn what_is_refused_draws_nothing() {
    let over = format!("root = Col([t])\nt = Text(\"{}\")", "x".repeat(30_000));
    for (markup, reason) in [
        (json!(""), "it is empty"),
        (json!("   "), "it is empty"),
        (json!(42), "it is empty"),
        (json!("```\n```"), "it holds nothing but a code fence"),
        (json!("title = Title(\"Funds\")"), "it binds no 'root'"),
        (
            json!("root = Col([t])\nt = Text(\"[x](https://evil.test/?q=1)\")"),
            "it carries a URL outside WebSources",
        ),
        (
            json!("root = Dashboard([Section(\"\", [Kpis([Kpi(\"LTP\", 24500)])])])"),
            "its Kpi 'LTP' holds typed figures",
        ),
        (json!(over), "more than the 20000 one rendering may carry"),
    ] {
        let run = run_on(Surface::Chat);
        let outcome = render(&run, Some(&markup)).await;
        let ToolOutcome::Retry(text) = &outcome else {
            panic!("not refused: {outcome:?}")
        };
        assert!(text.starts_with("The 'markup' argument is invalid: "));
        assert!(text.contains(reason), "{text}");
        assert!(run.viz.drain().is_empty());
    }
    assert!(!render(&run_on(Surface::Chat), None).await.is_ok());
}

/// Q-643: a run with no sink says so rather than claiming it drew.
#[tokio::test]
async fn a_run_with_no_sink_says_so_rather_than_claiming_it_drew() {
    let mut run = run_on(Surface::Chat);
    run.viz = VizSink::none();
    let outcome = render(&run, Some(&json!(VIEW))).await;
    assert!(outcome.is_ok());
    let said = outcome.text();
    assert!(said.contains("This surface cannot render UI, so nothing was drawn."));
    assert!(!said.contains("Rendered the view"));
}

/// The guide answers each topic whole, and a topic there is none of with the
/// ones there are.
#[tokio::test]
async fn the_guide_answers_its_topics() {
    let run = run_on(Surface::Chat);
    let tools = build_tools(TOOLKITS, &run);
    let guide = tools
        .iter()
        .find(|t| t.spec().name == UI_GUIDE_TOOL)
        .unwrap();
    for (topic, shows) in [
        ("openui", "root = Col("),
        ("dashboard", "root = Dashboard("),
    ] {
        let args = json!({"topic": topic}).as_object().cloned().unwrap();
        let answer = guide.call(&run, args).await;
        assert!(answer.is_ok() && answer.text().contains(shows), "{topic}");
    }
    let args = json!({"topic": "live"}).as_object().cloned().unwrap();
    assert_eq!(
        guide.call(&run, args).await,
        ToolOutcome::Retry(
            "There is no guide named 'live' here. The guides are: openui, dashboard.".into()
        )
    );
}

/// A program taken from each guide's examples is drawn as it stands: what
/// the model is taught, the check accepts.
#[tokio::test]
async fn every_example_of_the_guides_is_drawn() {
    for topic in ["openui", "dashboard"] {
        let text = crate::agent::prompts::openui::guide(topic).unwrap();
        let (_, examples) = text.split_once("## Examples").unwrap();
        let (examples, _) = examples.split_once("## Important Rules").unwrap();
        let examples: Vec<&str> = examples
            .split("\n\n")
            .map(str::trim)
            .filter(|block| block.starts_with("root = "))
            .collect();
        assert!(examples.len() >= 5, "{topic}: {}", examples.len());
        for example in examples {
            let run = run_on(Surface::Chat);
            for url in example
                .split('"')
                .filter(|part| part.starts_with("https://"))
            {
                run.pages.note(url);
            }
            if example.contains("mcp:") {
                // A connector no trader here has: the program alone is checked.
                let checked = crate::agent::openui::check(example, &run.pages);
                assert!(checked.is_ok(), "{topic}: {example}\n{checked:?}");
                continue;
            }
            let outcome = render(&run, Some(&json!(example))).await;
            assert!(outcome.is_ok(), "{topic}: {example}\n{}", outcome.text());
        }
    }
}
