//! SECURITY: nobody is there to approve what a pass keeps, so a chat that
//! has read text from outside OpenAlgo is passed over, as is every chat of a
//! bot with an uploaded skill on, and the journal of the bot says so.

use super::super::read::parse;
use super::super::store::{keep, unread, Found};
use super::*;
use crate::agent::bots::tests::page::{calls, with_a_page};
use crate::agent::skills::tests::service::{turn_on, upload};
use tokio_util::sync::CancellationToken;

/// The journal's calls, once there is one.
async fn told(h: &Harness) -> Value {
    within("the journal to say so", async {
        loop {
            let calls = journal(h, "calls").await;
            if calls != json!([]) {
                return calls;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
}

/// The page is read in the sixth message: what the trader said before it is
/// not read either, for an answer may have repeated the page.
#[tokio::test]
async fn a_chat_that_has_read_a_page_is_passed_over_and_the_journal_says_so() {
    let h = with_a_page(vec![calls("read_page", json!({})), said("It is a page.")]).await;
    switch(&h, true).await;
    let chat = chat_with(&h, None, &SAID[..5]);
    say(&h, Some(chat.id), "Read the page", json!([])).await;
    let calls = told(&h).await;
    assert_eq!(calls.as_array().unwrap().len(), 1);
    assert_eq!(
        (&calls[0]["tool"], &calls[0]["outcome"], &calls[0]["line"]),
        (
            &json!("noticing"),
            &json!("kept_nothing"),
            &json!("messages=6")
        )
    );
    assert_eq!(calls[0]["conversation_id"], chat.id);
    // Said once for these messages, and the page's chat is never read.
    pass(&h, &chat).await;
    says(&h, chat.id, &SAID);
    pass(&h, &chat).await;
    assert_eq!(journal(&h, "calls").await.as_array().unwrap().len(), 2);
    assert_eq!(asked(&h), 2, "the answer's two calls alone");
    assert_eq!(notes(&h), "");
}

/// An answer whose run could not be stored has still read what it has read.
#[tokio::test]
async fn an_answer_that_read_a_page_counts_before_it_is_stored() {
    let h = noticing(vec![lists(json!([uses_zerodha()]))]).await;
    let chat = chat_with(&h, None, &SAID);
    chat.outside.note();
    pass(&h, &chat).await;
    assert_eq!(asked(&h), 0);
    assert_eq!(told(&h).await[0]["outcome"], "kept_nothing");
}

/// The next answer reads a page while the model of the pass is asked.
#[tokio::test]
async fn nothing_is_kept_when_the_chat_reads_a_page_meanwhile() {
    let h = noticing(vec![]).await;
    let chat = chat_with(&h, None, &SAID);
    let stop = CancellationToken::new();
    let Found::Unread(read) = unread(h.ctx(), &chat, &stop).unwrap() else {
        panic!("a pass is due");
    };
    chat.outside.note();
    let items = parse(&json!([uses_zerodha()]).to_string());
    assert_eq!(keep(h.ctx(), &chat, &read, &items, &stop).unwrap(), 0);
    assert_eq!(notes(&h), "");
    assert_eq!(told(&h).await[0]["outcome"], "kept_nothing");
}

/// The model of a pass is not asked either. The skill switched off, the chats
/// it was on in are still passed over, and a new one is read.
#[tokio::test]
async fn a_bot_with_an_uploaded_skill_on_has_nothing_noticed() {
    let h = noticing(vec![
        said("Noted."),
        said("Noted."),
        said("Noted."),
        lists(json!([uses_zerodha()])),
    ])
    .await;
    upload(&h, "Risk half a percent.").await;
    turn_on(&h, "builtin", json!(["trade-plan"])).await;
    let chat = chat_with(&h, None, &SAID[..5]);
    say(&h, Some(chat.id), "I hold no stocks.", json!([])).await;
    let calls = told(&h).await;
    assert_eq!(
        (&calls[0]["tool"], &calls[0]["outcome"], &calls[0]["line"]),
        (
            &json!("noticing"),
            &json!("kept_nothing_skill"),
            &json!("messages=6")
        )
    );
    assert_eq!((asked(&h), notes(&h).as_str()), (1, ""));

    turn_on(&h, "builtin", json!([])).await;
    says(&h, chat.id, &SAID);
    say(&h, Some(chat.id), "I hold no stocks.", json!([])).await;
    within("the journal to say so again", async {
        loop {
            let calls = journal(&h, "calls").await;
            let outcomes = calls.as_array().unwrap().iter().map(|c| &c["outcome"]);
            if outcomes
                .filter(|outcome| *outcome == "kept_nothing")
                .count()
                == 1
            {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await;
    assert_eq!((asked(&h), notes(&h).as_str()), (2, ""));

    let other = chat_with(&h, None, &SAID[..5]);
    say(&h, Some(other.id), "I hold no stocks.", json!([])).await;
    within("the sentence to be kept", async {
        while !notes(&h).ends_with(ZERODHA) {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await;
}
