//! Who a held question may be answered by; the rest of it is tested with a
//! whole app (`chat_apps/tests/questions.rs`).

use super::*;
use crate::agent::chat_apps::store::Pairing;
use crate::agent::chat_apps::tests::own_bots::{OwnBots, PICKED};
use async_trait::async_trait;

struct Reports;

#[async_trait]
impl Keeper for Reports {
    async fn sent(&self, _: &Arc<AppState>, _: i64, _: ChannelName, _: &str) {}
}

const DISCORD: ChannelName = ChannelName::Discord;

fn of(app: &AppState) -> Pairing {
    let conn = app.sqlite.conn().unwrap();
    store::in_app(&conn, "trader", DISCORD).unwrap().unwrap()
}

/// SECURITY: where others read along, a message of the trader's answers no
/// report.
#[tokio::test]
async fn a_question_is_answered_in_the_private_chat_only() {
    let b = OwnBots::new(vec![]).await;
    b.connect("discord").await;
    b.pair_discord().await;
    let app = b.h.ctx();
    let pairing = of(app);
    let asked = Asked {
        question: Question {
            asks: Arc::new(Asks {
                item: "run-7".into(),
                bot: None,
                subject: "Morning".into(),
                question: "Shall I look on?".into(),
            }),
            keeper: &Reports,
            row: 7,
        },
        account: pairing.account.clone(),
        tie: pairing.tie(),
        session: "s1".into(),
    };
    hold(app, asked);
    let questions = &app.agent.chat_apps().questions;
    let take = |account: &Account| questions.take(account, pairing.tie(), "s1", app.now());
    let mut there = pairing.account.clone();
    there.reply_to = Some(PICKED.into());
    assert!(take(&there).is_empty());
    assert_eq!(take(&pairing.account).len(), 1);
}
