use super::*;
use crate::agent::engines::DESKTOP_ONLY;
use serde_json::{json, Map};

#[tokio::test]
async fn a_server_says_where_engines_run() {
    let now = crate::agent::tools::testkit::friday_morning();
    let t = crate::state::testing::build(crate::brokers::BrokerRegistry::new(), now);
    let listing = list(&t.ctx, true).await.unwrap();
    assert_eq!(listing["data"]["engines"], json!([]));
    assert_eq!(listing["data"]["not_here"], DESKTOP_ONLY);
    for refused in [
        check_again(&t.ctx).await,
        change(&t.ctx, true, "claude_code", &Map::new()).await,
        add_model(&t.ctx, "claude_code", &Map::new()).await,
    ] {
        assert_eq!(refused.unwrap_err().message(), DESKTOP_ONLY);
    }
}
