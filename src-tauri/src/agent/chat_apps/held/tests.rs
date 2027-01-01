use super::*;
use crate::agent::chat_apps::store::{self, Switches};
use crate::messaging::channels::ChannelName;
use rusqlite::Connection;

const TELEGRAM: ChannelName = ChannelName::Telegram;

fn now() -> DateTime<Utc> {
    DateTime::from_timestamp(1_790_000_000, 0).unwrap()
}

fn account(id: &str, chat: &str) -> Account {
    Account {
        app: TELEGRAM,
        id: id.into(),
        chat: chat.into(),
        through: "123456".into(),
        label: "@trader".into(),
        reply_to: None,
    }
}

fn store() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE ag_conversation (id INTEGER PRIMARY KEY);")
        .unwrap();
    store::migrate(&conn).unwrap();
    conn
}

fn paired(conn: &Connection) -> Pairing {
    store::pair(conn, "trader", &account("7", "7"), now()).unwrap()
}

fn card_for(pairing: &Pairing) -> Card {
    Card {
        account: pairing.account.clone(),
        tie: pairing.tie(),
        session: "s1".into(),
        item: 3,
        can_approve: true,
        saw: None,
    }
}

/// The web's `test_a_press_is_taken_only_from_its_account`.
#[test]
fn a_request_is_for_the_account_the_pairing_and_the_session_it_was_sent_in() {
    let conn = store();
    let first = paired(&conn);
    let card = card_for(&first);
    assert!(card.is_for(&first, "s1"));
    assert!(!card.is_for(&first, "s2"), "signed in again");
    for account in [account("8", "7"), account("7", "-100")] {
        let mut other = first.clone();
        other.account = account;
        assert!(!card.is_for(&other, "s1"));
    }
    for off in [
        Switches {
            trading: Some(false),
            enabled: None,
        },
        Switches {
            trading: None,
            enabled: Some(false),
        },
    ] {
        let on = Switches {
            trading: Some(true),
            enabled: Some(true),
        };
        store::switch(&conn, "trader", TELEGRAM, on).unwrap();
        let before = store::in_app(&conn, "trader", TELEGRAM).unwrap().unwrap();
        assert!(card_for(&before).is_for(&before, "s1"));
        store::switch(&conn, "trader", TELEGRAM, off).unwrap();
        store::switch(&conn, "trader", TELEGRAM, on).unwrap();
        let after = store::in_app(&conn, "trader", TELEGRAM).unwrap().unwrap();
        assert!(!card_for(&before).is_for(&after, "s1"), "{:?}", off);
    }
    store::unpair(&conn, "trader", TELEGRAM).unwrap();
    assert!(!card.is_for(&paired(&conn), "s1"), "paired again");
}

#[test]
fn a_button_answers_its_request_for_a_day() {
    let conn = store();
    let card = card_for(&paired(&conn));
    let cards = Cards::default();
    let token = cards.hold(card.clone(), now()).token;
    let other = cards.hold(card, now()).token;
    assert_ne!(token, other);
    assert_eq!(token.len(), 12);
    assert_eq!(cards.of(&token, now()).unwrap().item, 3);
    assert!(cards.of(&token[1..], now()).is_none());
    let day = Duration::hours(24);
    assert!(cards
        .of(&token, now() + day - Duration::seconds(1))
        .is_some());
    assert!(cards.of(&token, now() + day).is_none());
    cards.drop_one(&token);
    assert!(cards.of(&token, now()).is_none());
    cards.forget();
    assert!(cards.of(&other, now()).is_none());
}

/// Where the answer is typed, its number says which request it is for.
#[test]
fn a_number_names_one_request_of_the_account_it_was_sent_to() {
    let conn = store();
    let card = card_for(&paired(&conn));
    let cards = Cards::default();
    let me = card.account.clone();
    assert!(!cards.any_of(&me, now()));
    let sent: Vec<Button> = (0..MOST).map(|_| cards.hold(card.clone(), now())).collect();
    let mut numbers: Vec<u16> = sent.iter().map(|b| b.number).collect();
    assert!(numbers.iter().all(|n| NUMBERS.contains(n)));
    numbers.sort_unstable();
    numbers.dedup();
    assert_eq!(numbers.len(), MOST, "no two have the same");

    let day = Duration::hours(24);
    for button in &sent {
        let named = cards.numbered(&me, button.number, now());
        assert_eq!(named.as_ref(), Some(&button.token));
        for other in [account("8", "7"), account("7", "-100")] {
            assert!(cards.numbered(&other, button.number, now()).is_none());
        }
        assert!(cards.numbered(&me, button.number, now() + day).is_none());
    }
    assert!(cards.any_of(&me, now()));
    assert!(!cards.any_of(&account("8", "7"), now()));
    assert!(!cards.any_of(&me, now() + day));
}

#[test]
fn the_oldest_requests_go_first() {
    let conn = store();
    let card = card_for(&paired(&conn));
    let cards = Cards::default();
    let tokens: Vec<String> = (0..MOST + 2)
        .map(|_| cards.hold(card.clone(), now()).token)
        .collect();
    let kept = tokens.iter().filter(|t| cards.of(t, now()).is_some());
    assert_eq!(kept.count(), MOST);
    assert!(cards.of(&tokens[1], now()).is_none());
    assert!(cards.of(&tokens[2], now()).is_some());
}
