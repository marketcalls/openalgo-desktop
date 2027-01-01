//! A switch of the trader's that keeps an ability off, through a whole turn:
//! the run names it, its card opens its page, and nothing turns it on.

use super::*;
use crate::agent::contract::tool::Surface;
use crate::agent::settings::update;

/// The names of the tools the provider was sent for request `n`.
fn offered(h: &Harness, n: usize) -> Vec<String> {
    h.fake.sent()[n]["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t["function"]["name"].as_str())
        .map(str::to_string)
        .collect()
}

#[tokio::test]
async fn an_order_asked_for_with_trading_off_shows_the_switchs_card() {
    let h = harness(vec![
        Reply::Calls(vec![(
            "c1",
            "show_setting",
            json!({"switch": "trading"}).to_string(),
        )]),
        Reply::Text(vec!["Placing orders is off."]),
    ])
    .await;
    let asked = json!({"message": "Buy 1 SBIN", "trading_enabled": true});
    let (_, f, raw) = h.chat("/agent/api/chat/stream", asked).await;
    let card = f
        .iter()
        .find(|x| x["type"] == "viz")
        .unwrap_or_else(|| panic!("{}", raw));
    assert_eq!(card["kind"], "setting_off");
    assert_eq!(card["spec"]["path"], "/agent/config/trading");
    let tools = offered(&h, 0);
    assert!(tools.iter().any(|t| t == "show_setting"));
    assert!(!tools.iter().any(|t| t == "place_order"));
    let prompt = h.fake.sent()[0]["messages"][0]["content"].to_string();
    assert!(
        prompt.contains("[trading] in Agent settings, Trading"),
        "{}",
        prompt
    );
    let now = h.ctx().agent.policy().settings(h.ctx(), Surface::Chat);
    assert!(!now.trading_enabled, "the card turned nothing on");
}

#[tokio::test]
async fn with_trading_on_no_switch_is_named_and_no_card_is_offered() {
    let h = harness(vec![Reply::Text(vec!["Yes."])]).await;
    let on = json!({"trading_enabled": true});
    update(h.ctx(), on.as_object().unwrap()).unwrap();
    let asked = json!({"message": "Can you trade?", "trading_enabled": true});
    h.chat("/agent/api/chat/stream", asked).await;
    let tools = offered(&h, 0);
    assert!(tools.iter().any(|t| t == "place_order"));
    assert!(!tools.iter().any(|t| t == "show_setting"));
    let prompt = h.fake.sent()[0]["messages"][0]["content"].to_string();
    assert!(!prompt.contains("Switches off"), "{}", prompt);
}
