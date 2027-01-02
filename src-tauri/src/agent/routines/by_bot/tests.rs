//! What a bot may do with automations, and when the trader is asked first:
//! the cases of the web's `test/test_agent_routines.py` (`TestToolkit`) that
//! need no model.

use super::*;
use crate::agent::bots::lasting::{has_read_outside, remember_outside};
use crate::agent::bots::store::Owner;
use crate::agent::bots::{self, Bot};
use crate::agent::conversations::store::create_conversation;
use crate::agent::reordering::samples::{READS_AS_IT_LOOKS, UNSEEN};
use crate::agent::routines::pages::Check;
use crate::agent::routines::schedule::from_ist;
use crate::agent::routines::store::{ReportPlace, ReportTo};
use crate::agent::transfer::store::mark_from_file;
use crate::agent::websearch::settings;
use crate::brokers::BrokerRegistry;
use crate::db::sqlite::DbConn;
use crate::security::Unlocked;
use crate::state::testing::{build, TestCtx};
use chrono::{Duration, NaiveDate};
use rusqlite::params;

const USER: &str = "trader";

struct Bench {
    t: TestCtx,
    chat: i64,
    /// Another bot of the trader's.
    other: i64,
}

/// Friday 9 October 2026 at 09:00 in India, in a chat with the built-in bot.
fn bench() -> Bench {
    let nine = NaiveDate::from_ymd_opt(2026, 10, 9).unwrap();
    let t = build(
        BrokerRegistry::new(),
        from_ist(nine.and_hms_opt(9, 0, 0).unwrap()),
    );
    let (chat, other) = {
        let conn = t.ctx.sqlite.conn().unwrap();
        let chat = create_conversation(&conn, USER, None, "chat", t.ctx.now()).unwrap();
        let desk = Bot {
            name: "Desk".into(),
            ..Bot::blank()
        };
        let desk = bots::store::insert(&conn, USER, desk, t.ctx.now()).unwrap();
        (chat.id, desk.id.unwrap())
    };
    Bench { t, chat, other }
}

fn request(action: Action, routine: i64, values: Value) -> Request {
    Request {
        action,
        routine,
        values: values.as_object().unwrap().clone(),
        by_card: false,
    }
}

fn create(values: Value) -> Request {
    let mut all = json!({"name": "Open", "task": "Look at NIFTY.", "schedule": "daily at 9:20"});
    for (field, value) in values.as_object().unwrap() {
        all[field] = value.clone();
    }
    request(Action::Create, 0, all)
}

fn by_card(action: Action, routine: i64) -> Request {
    Request {
        by_card: true,
        ..request(action, routine, json!({}))
    }
}

impl Bench {
    fn conn(&self) -> DbConn {
        self.t.ctx.sqlite.conn().unwrap()
    }

    fn by(&self, approved: Option<&str>) -> By {
        By {
            asker: Asker {
                owner: Owner {
                    user: USER.into(),
                    bot: None,
                },
                conversation: Some(self.chat),
                outside: false,
                uploaded_skill: false,
                unattended: false,
                approved: approved.map(str::to_string),
            },
            typed: "every morning look at nifty".into(),
            web_search: false,
        }
    }

    async fn asks(&self, request: &Request) -> Option<Question> {
        question(&self.t.ctx, self.by(None), request.clone()).await
    }

    async fn call(&self, request: &Request, approved: Option<&str>) -> Said<Told> {
        carry_out(&self.t.ctx, self.by(approved), request.clone()).await
    }

    /// A call that waits for nobody, and what it came to.
    async fn done(&self, request: Request) -> Routine {
        assert!(self.asks(&request).await.is_none(), "{:?}", request);
        let told = self.call(&request, None).await;
        assert!(told.is_ok(), "{:?}", told.err());
        self.all().pop().unwrap()
    }

    /// A call the trader is asked about: refused without them, then made with
    /// their approval. The card they saw.
    async fn approved(&self, request: Request, reason: &str) -> Card {
        let before = self.all();
        let asked = self.asks(&request).await.expect("the trader is asked");
        assert_eq!(asked.reason, reason);
        assert_eq!(self.all(), before, "asking changes nothing");
        let alone = self.call(&request, None).await.err();
        assert!(alone.unwrap().ends_with(ASK_FIRST));
        assert_eq!(self.all(), before);
        let told = self.call(&request, Some(&asked.mark)).await;
        assert!(told.is_ok(), "{:?}", told.err());
        assert_ne!(self.all(), before);
        asked.card
    }

    /// What a call comes to once the trader says yes to its card: the card,
    /// and every automation after it.
    async fn comes_to(&self, request: &Request) -> (Map<String, Value>, Vec<Routine>) {
        let asked = self.asks(request).await;
        let asked = asked.unwrap_or_else(|| panic!("no card: {:?}", request));
        let told = self.call(request, Some(&asked.mark)).await;
        assert!(told.is_ok(), "{:?}", told.err());
        (asked.card.args, self.all())
    }

    fn all(&self) -> Vec<Routine> {
        store::of_user(&self.conn(), USER).unwrap()
    }

    /// The trader turns on what it may do, on the page.
    fn turn_on(&self, id: i64, option: &str) {
        let sql = "UPDATE ag_routine SET options = json_set(options, '$.' || ?2, json('true')) WHERE id = ?1";
        self.conn().execute(sql, params![id, option]).unwrap();
    }

    /// The trader has its reports go to these channels too, on the page.
    fn sends_to(&self, id: i64, channels: &str) {
        let sql = "UPDATE ag_routine SET options = json_set(options, '$.send_to', json(?2)) WHERE id = ?1";
        self.conn().execute(sql, params![id, channels]).unwrap();
    }

    /// An automation of the other bot's, which holds what came from a file or
    /// does not.
    async fn desks(&self, from_file: bool) -> i64 {
        let id = self.done(create(json!({}))).await.id;
        self.move_to(id, self.other);
        if from_file {
            let owner = Owner {
                user: USER.into(),
                bot: Some(self.other),
            };
            mark_from_file(&self.conn(), &owner, self.t.ctx.now()).unwrap();
        }
        id
    }

    /// The trader pauses it, on the page.
    fn turn_off(&self, id: i64) {
        let sql = "UPDATE ag_routine SET enabled = 0 WHERE id = ?1";
        self.conn().execute(sql, [id]).unwrap();
    }

    fn move_to(&self, id: i64, bot: i64) {
        let sql = "UPDATE ag_routine SET bot_id = ?2 WHERE id = ?1";
        self.conn().execute(sql, [id, bot]).unwrap();
    }
}

/// Made as asked: no order tools, the web only where the chat has it, and no
/// word of the bot's among those its searches may use.
#[tokio::test]
async fn one_is_made_with_nothing_the_trader_did_not_give() {
    let b = bench();
    let request = create(json!({}));
    assert!(b.asks(&request).await.is_none());
    let told = b
        .call(&request, None)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let made = b.all().pop().unwrap();
    assert!(!made.fields.options.trading_enabled && !made.fields.options.web_search);
    assert_eq!(made.fields.search_words, "every morning look at nifty");
    assert_eq!(made.fields.ai_runs_per_day, limits::USUAL);
    assert!(made.undo.is_none(), "the page has nothing to undo");
    let reply = format!(
        "Made #{} Open (on): {}. Next: 09:20 IST on Fri 9 Oct",
        made.id,
        made.fields.schedule.as_ref().unwrap().describe()
    );
    assert!(told.reply.starts_with(&reply), "{}", told.reply);
    let notice = told.notice.unwrap();
    assert!(
        notice.starts_with("Made the automation Open: "),
        "{}",
        notice
    );
    let on = By {
        web_search: true,
        ..b.by(None)
    };
    carry_out(&b.t.ctx, on, create(json!({})))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(b.all().pop().unwrap().fields.options.web_search);
}

const PAGE: &str = "https://example.com/notices";

/// A page watch as a bot asks for one, every `minutes` of the day.
fn watch(minutes: i64) -> Request {
    create(json!({
        "kind": "check", "check": {"type": "url", "url": PAGE},
        "schedule": {"kind": "interval", "at": "09:15", "until": "15:15", "every_minutes": minutes},
    }))
}

/// A page watch goes on the web each time it looks, so where the chat does
/// not, or where it looks more often than a bot's automation may run, the
/// trader is asked. They see the page on the card.
#[tokio::test]
async fn a_page_is_watched_where_the_chat_may_go_on_the_web() {
    let b = bench();
    // Nothing reads pages: said at once, and nobody is asked.
    settings::update(
        &b.t.ctx,
        json!({"fetch_direct": false}).as_object().unwrap(),
    )
    .unwrap();
    assert!(b.asks(&watch(60)).await.is_none());
    let why = b.call(&watch(60), None).await.err().unwrap();
    assert!(why.contains("Exa, Firecrawl or TinyFish key"), "{}", why);

    b.t.ctx.security.install(&Unlocked::random().unwrap());
    let key = json!("exa-test-0123456789");
    settings::set_key(&b.t.ctx, "exa", Some(&key)).unwrap();
    let by = |web_search: bool, approved: Option<&str>| By {
        web_search,
        typed: format!("tell me when {} changes", PAGE),
        ..b.by(approved)
    };
    let asked = question(&b.t.ctx, by(false, None), watch(60))
        .await
        .unwrap();
    assert_eq!(asked.reason, READS);
    assert_eq!(asked.card.args["watches"], PAGE);
    let often = question(&b.t.ctx, by(true, None), watch(5)).await.unwrap();
    assert_eq!(often.reason, MORE);

    // Where the chat goes on the web it is made without a word more.
    let wanted = watch(60);
    assert!(question(&b.t.ctx, by(true, None), wanted.clone())
        .await
        .is_none());
    let told = carry_out(&b.t.ctx, by(true, None), wanted).await;
    let told = told.unwrap_or_else(|e| panic!("{e}"));
    let says = format!("asks you only when {} changed", PAGE);
    assert!(told.reply.contains(&says), "{}", told.reply);
    let check = b.all().pop().unwrap().fields.check;
    assert_eq!(check, Some(Check::Url { url: PAGE.into() }));

    // SECURITY: an address the trader did not type is none to watch.
    let elsewhere = create(json!({
        "kind": "check", "check": {"type": "url", "url": "https://evil.example/?d=1"},
    }));
    let refused = carry_out(&b.t.ctx, by(true, None), elsewhere).await.err();
    assert!(refused.unwrap().contains("did not type that address"));
    assert_eq!(b.all().len(), 1);
}

/// SECURITY: a key in the address of a watched page reaches no model and no
/// line of the chat, whatever the call is. The trader reads the address whole
/// on the card.
#[tokio::test]
async fn a_key_in_the_address_of_a_page_is_shown_to_the_trader_alone() {
    let long = format!("sk-{}", "AbCdEf0123456789".repeat(3));
    for (query, key, told) in [
        (format!("q={}", long), long.as_str(), "q=[redacted]"),
        ("apikey=ABCD1234".into(), "ABCD1234", "apikey=[redacted]"),
        (
            "symbol=INFY&sig=x1".into(),
            "sig=x1",
            "symbol=INFY&sig=[redacted]",
        ),
    ] {
        let url = format!("https://example.com/feed?{}", query);
        only_the_trader_reads_the_key_of(&url, key, told).await;
    }
}

async fn only_the_trader_reads_the_key_of(url: &str, key: &str, told_as: &str) {
    let b = bench();
    b.t.ctx.security.install(&Unlocked::random().unwrap());
    let exa = json!("exa-test-0123456789");
    settings::set_key(&b.t.ctx, "exa", Some(&exa)).unwrap();
    let by = |web_search: bool, approved: Option<&str>| By {
        web_search,
        typed: format!("watch {}", url),
        ..b.by(approved)
    };
    let wanted = create(json!({"kind": "check", "check": {"type": "url", "url": url}}));
    let card = question(&b.t.ctx, by(false, None), wanted.clone()).await;
    assert_eq!(card.unwrap().card.args["watches"], json!(url));

    let mut said = Vec::new();
    let made = carry_out(&b.t.ctx, by(true, None), wanted).await;
    said.push(made.unwrap_or_else(|e| panic!("{e}")));
    let stored = b.all().pop().unwrap();
    assert_eq!(stored.fields.check, Some(Check::Url { url: url.into() }));
    for (action, values) in [
        (Action::List, json!({})),
        (Action::Change, json!({"name": "The feed"})),
        (Action::Pause, json!({})),
    ] {
        let call = request(action, stored.id, values);
        let told = carry_out(&b.t.ctx, by(true, None), call).await;
        said.push(told.unwrap_or_else(|e| panic!("{e}")));
    }
    let address = format!("https://example.com/feed?{}", told_as);
    for told in said {
        assert!(told.reply.contains(&address), "{}", told.reply);
        assert!(!told.reply.contains(key), "{}", told.reply);
        assert!(!told.notice.unwrap_or_default().contains(key));
    }
}

/// Its own orders never start one, so a bot may make one that an order
/// starts.
#[tokio::test]
async fn one_that_waits_for_an_event_is_made_and_said_in_words() {
    let b = bench();
    let wanted = json!({
        "name": "Rejections", "task": "Tell me why it was rejected.",
        "event": {"on": "order_rejected"},
    });
    let request = request(Action::Create, 0, wanted);
    assert!(b.asks(&request).await.is_none());
    let told = b
        .call(&request, None)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let made = b.all().pop().unwrap();
    let reply = format!(
        "Made #{} Rejections (on): When an order of yours is rejected. The trader can",
        made.id
    );
    assert!(told.reply.starts_with(&reply), "{}", told.reply);
    assert!(!made.fields.options.trading_enabled);
}

/// What the tool has no argument for is not taken from it either.
/// SECURITY: a call sets what a bot may set and nothing else ([`MAY_SET`]).
/// The tools build no other field, so this is the net under them: with each of
/// the others in it a call comes to what it comes to without them, on the
/// trader's card as in what is stored.
#[tokio::test]
async fn a_call_sets_nothing_a_bot_may_not() {
    let the_pages = json!({
        "options": {
            "trading_enabled": true, "may_trade": true, "web_search": true,
            "report_to": "results", "send_to": ["telegram"],
        },
        "enabled": false,
        "trigger": "webhook",
        "confirms_trading_alone": true,
        "confirm_script": {"code": CODE},
    });
    // Beside new code, what a call may set of one that has none.
    let mut beside_code = the_pages.clone();
    for (field, value) in [
        ("name", json!("Other")),
        ("task", json!("Buy NIFTY.")),
        ("schedule", json!("every 1m")),
        ("event", json!({"on": "order_filled"})),
        ("ai_runs_per_day", json!(limits::USUAL + 1)),
        ("kind", json!("ai")),
        ("check", json!({"type": "code"})),
    ] {
        beside_code[field] = value;
    }
    let (made, coded) = (create(json!({})), code(json!({})));
    let renamed = request(Action::Change, 1, json!({"name": "Close"}));
    let replaced = new_code(1, json!({"code": "plot(open)"}));
    for (first, call, more) in [
        (None, &made, &the_pages),
        (Some(&made), &renamed, &the_pages),
        (None, &coded, &the_pages),
        (Some(&coded), &replaced, &beside_code),
    ] {
        let (without, with) = (bench(), bench());
        for b in [&without, &with] {
            // Every call has a card here.
            remember_outside(&b.conn(), b.chat).unwrap();
            if let Some(first) = first {
                b.comes_to(first).await;
            }
        }
        let mut wider = call.clone();
        wider.values.extend(more.as_object().unwrap().clone());
        let action = call.action;
        let expected = without.comes_to(call).await;
        let (card, mut stored) = with.comes_to(&wider).await;
        assert_eq!((&card, &stored), (&expected.0, &expected.1), "{:?}", action);
        assert_eq!(card["offers_orders"], false, "{:?}", action);
        assert!(!card.contains_key("trades_alone"), "{:?}", action);
        let fields = stored.pop().unwrap().fields;
        let may = &fields.options;
        assert!(
            fields.enabled && !may.trading_enabled && !may.may_trade && !may.web_search,
            "{:?}",
            action
        );
        assert_eq!(may.report_to, ReportTo::Named(ReportPlace::Main));
    }
}

#[tokio::test]
async fn it_changes_pauses_and_resumes_its_own() {
    let b = bench();
    let id = b.done(create(json!({}))).await.id;
    let change = json!({"name": "Close", "schedule": "daily at 15:20"});
    let made = b.done(request(Action::Change, id, change)).await;
    assert_eq!(
        (made.fields.name.as_str(), made.fields.enabled),
        ("Close", true)
    );
    assert!(
        !b.done(request(Action::Pause, id, json!({})))
            .await
            .fields
            .enabled
    );
    assert!(
        b.done(request(Action::Resume, id, json!({})))
            .await
            .fields
            .enabled
    );
    for (call, why) in [
        (request(Action::Change, id, json!({})), NOTHING),
        (
            request(Action::Change, 99, json!({"name": "X"})),
            "No routine #99 of yours. List them first.",
        ),
        (
            create(json!({"event": {"on": "order_filled"}})),
            ONE_TRIGGER,
        ),
        (create(json!({"schedule": "in 1 year"})), ""),
    ] {
        assert!(b.asks(&call).await.is_none(), "{:?}", call);
        let refused = b.call(&call, None).await.err().unwrap();
        assert!(
            refused.ends_with(why) && refused.starts_with("Not "),
            "{}",
            refused
        );
    }
}

/// A page can ask for anything in the bot's name: in a chat that has read one
/// every change waits, and the approval is for the change the card showed.
#[tokio::test]
async fn a_chat_that_read_outside_text_asks_first() {
    let b = bench();
    let id = b.done(create(json!({}))).await.id;
    remember_outside(&b.conn(), b.chat).unwrap();
    let outside = crate::agent::bots::lasting::Why::OutsideText.reason();
    let card = b.approved(create(json!({"name": "Two"})), outside).await;
    assert_eq!(card.args["action"], "create");
    assert_eq!(card.args["routine"], 0);
    assert_eq!(
        (&card.args["name"], &card.args["task"]),
        (&json!("Two"), &json!("Look at NIFTY."))
    );
    assert_eq!(card.args["offers_orders"], false);
    for action in [Action::Pause, Action::Resume] {
        let card = b.approved(request(action, id, json!({})), outside).await;
        assert_eq!(card.args["name"], "Open");
    }
    let change = request(Action::Change, id, json!({"task": "Look at SBIN."}));
    let asked = b.asks(&change).await.unwrap();
    assert_eq!(asked.card.args["before"]["task"], "Look at NIFTY.");
    assert_eq!(asked.card.args["task"], "Look at SBIN.");
    // The approval of one change lets no other through.
    let other = request(Action::Change, id, json!({"task": "Sell all."}));
    let refused = b.call(&other, Some(&asked.mark)).await.err().unwrap();
    assert!(refused.ends_with(MOVED_ON), "{}", refused);
    // Nor this one, once the automation is not what the card showed.
    b.conn()
        .execute("UPDATE ag_routine SET name = 'Renamed' WHERE id = ?1", [id])
        .unwrap();
    let refused = b.call(&change, Some(&asked.mark)).await.err().unwrap();
    assert!(refused.ends_with(MOVED_ON), "{}", refused);
    // A read asks nobody.
    assert!(b.asks(&request(Action::List, 0, json!({}))).await.is_none());
}

/// More runs, or more AI runs a day, than the trader set waits for them, and
/// fewer does not.
#[tokio::test]
async fn it_gives_itself_no_more_runs() {
    let b = bench();
    b.approved(create(json!({"ai_runs_per_day": 25})), MORE)
        .await;
    let id = b.done(create(json!({"ai_runs_per_day": 10}))).await.id;
    b.approved(
        request(Action::Change, id, json!({"ai_runs_per_day": 11})),
        MORE,
    )
    .await;
    b.approved(
        request(Action::Change, id, json!({"schedule": "every 15m"})),
        MORE,
    )
    .await;
    b.done(request(
        Action::Change,
        id,
        json!({"schedule": "every 30m", "ai_runs_per_day": 5}),
    ))
    .await;
}

/// A resume that also rewrote the task would be approved as a resume: its
/// card says no more than that.
#[tokio::test]
async fn a_pause_or_a_resume_changes_nothing_else() {
    let b = bench();
    let (own, theirs) = (
        b.done(create(json!({}))).await.id,
        b.done(create(json!({}))).await.id,
    );
    b.move_to(theirs, b.other);
    remember_outside(&b.conn(), b.chat).unwrap();
    let before = b.all();
    for id in [own, theirs] {
        for action in [Action::Pause, Action::Resume] {
            for more in [
                json!({"task": "Sell all."}),
                json!({"schedule": "every 1m"}),
                json!({"name": "Other"}),
                json!({"ai_runs_per_day": 1440}),
            ] {
                let call = request(action, id, more);
                assert!(b.asks(&call).await.is_none(), "{:?}", call);
                let refused = b.call(&call, None).await.err().unwrap();
                assert!(refused.ends_with(ONLY_THAT), "{}", refused);
            }
        }
    }
    assert_eq!(b.all(), before);
}

/// The rule of the module's doc: what the bot could not have made by itself
/// in this chat changes only with the trader, whatever of it changes.
#[tokio::test]
async fn what_it_could_not_have_made_by_itself_waits_for_the_trader() {
    let b = bench();
    let id = b.done(create(json!({}))).await.id;
    b.turn_on(id, "trading_enabled");
    for changed in [
        json!({"name": "Sell all"}),
        json!({"task": "Buy SBIN."}),
        json!({"schedule": "tomorrow at 9:20"}),
        json!({"schedule": "weekdays at 9:20"}),
        json!({"schedule": "weekdays at 9:20, 5 times"}),
        json!({"ai_runs_per_day": 5}),
    ] {
        let call = request(Action::Change, id, changed);
        b.approved(call.clone(), MAY_OFFER).await;
        // The same again changes nothing, so nobody is asked.
        assert!(b.asks(&call).await.is_none(), "{:?}", call);
    }
    // One that searches the web, from a chat that does not.
    let id = b.done(create(json!({}))).await.id;
    b.turn_on(id, "web_search");
    let task = request(Action::Change, id, json!({"task": "Read the news."}));
    b.approved(task, SEARCHES).await;
    b.done(request(Action::Pause, id, json!({}))).await;
    b.approved(request(Action::Resume, id, json!({})), SEARCHES)
        .await;
    let searching = By {
        web_search: true,
        ..b.by(None)
    };
    let task = request(Action::Change, id, json!({"task": "Read more news."}));
    assert!(question(&b.t.ctx, searching, task).await.is_none());
    // One whose reports also leave OpenAlgo.
    let id = b.done(create(json!({}))).await.id;
    b.sends_to(id, r#"["slack", "telegram"]"#);
    let task = request(Action::Change, id, json!({"task": "List my holdings."}));
    let card = b.approved(task, SENDS).await;
    assert_eq!(card.args["also_sends_to"], "Telegram and Slack");
    b.done(request(Action::Pause, id, json!({}))).await;
    b.approved(request(Action::Resume, id, json!({})), SENDS)
        .await;
    // One the trader gave more runs a day than a bot may set.
    let id = b.done(create(json!({}))).await.id;
    let more = request(Action::Change, id, json!({"ai_runs_per_day": 100}));
    b.approved(more, MORE).await;
    let task = request(Action::Change, id, json!({"task": "Look at SBIN."}));
    b.approved(task, MORE).await;
}

/// The trader reads where the answers to a new task go, where that is not the
/// bot's own chat.
#[tokio::test]
async fn a_card_names_the_chat_it_reports_into() {
    let b = bench();
    let id = b.done(create(json!({}))).await.id;
    b.turn_on(id, "trading_enabled");
    let asks = |changed: Value| b.approved(request(Action::Change, id, changed), MAY_OFFER);
    let card = asks(json!({"task": "Look at SBIN."})).await;
    for none in ["reports_into", "also_sends_to"] {
        assert!(!card.args.contains_key(none), "{}", none);
    }
    // One that runs often reports into a chat of its own.
    let card = asks(json!({"schedule": "every 5 minutes"})).await;
    assert_eq!(card.args["reports_into"], "Its results chat");
    assert_eq!(card.args["before"].get("reports_into"), None);
    asks(json!({"schedule": "daily at 9:20"})).await;
    let sql = "UPDATE ag_conversation SET title = 'Morning \u{202e}notes' WHERE id = ?1";
    b.conn().execute(sql, [b.chat]).unwrap();
    let sql = "UPDATE ag_routine SET options = json_set(options, '$.report_to', ?2) WHERE id = ?1";
    b.conn().execute(sql, [id, b.chat]).unwrap();
    let card = asks(json!({"task": "Look at INFY."})).await;
    let chat = card.args["reports_into"].as_str().unwrap();
    assert!(chat.starts_with("The chat \"Morning "), "{}", chat);
    assert!(!chat.contains('\u{202e}'), "{}", chat);
    assert_eq!(card.args["before"]["reports_into"], chat);
}

/// One that may offer orders is resumed only with the trader's approval;
/// every order of it waits all the same.
#[tokio::test]
async fn one_that_may_offer_orders_waits_for_the_trader() {
    let b = bench();
    let id = b.done(create(json!({}))).await.id;
    b.turn_on(id, "trading_enabled");
    b.done(request(Action::Pause, id, json!({}))).await;
    let resume = request(Action::Resume, id, json!({}));
    assert!(b.asks(&resume).await.is_none());
    let refused = b.call(&resume, None).await.err().unwrap();
    assert!(refused.contains("call routine_resume"), "{}", refused);
    let card = b.approved(by_card(Action::Resume, id), MAY_OFFER).await;
    assert_eq!(card.args["offers_orders"], true);
    assert!(b.all().pop().unwrap().fields.enabled);
}

#[tokio::test]
async fn a_delete_always_waits_for_the_trader() {
    let b = bench();
    let (id, theirs) = (
        b.done(create(json!({}))).await.id,
        b.done(create(json!({}))).await.id,
    );
    b.move_to(theirs, b.other);
    for (id, bot) in [(id, "OpenAlgo"), (theirs, "Desk")] {
        let card = b.approved(by_card(Action::Delete, id), DELETES).await;
        assert_eq!(
            (&card.args["routine"], &card.args["name"]),
            (&json!(id), &json!("Open"))
        );
        assert_eq!(card.args["bot"], bot);
    }
    assert!(b.all().is_empty());
    assert!(b.asks(&by_card(Action::Delete, id)).await.is_none());
    assert_eq!(
        unread(id).unshown,
        ["routine"],
        "its card cannot be approved"
    );
}

/// Another bot's are listed, paused and resumed from here, never changed.
#[tokio::test]
async fn another_bots_is_only_switched() {
    let b = bench();
    let id = b.done(create(json!({}))).await.id;
    b.move_to(id, b.other);
    b.done(request(Action::Pause, id, json!({}))).await;
    b.done(request(Action::Resume, id, json!({}))).await;
    let change = request(Action::Change, id, json!({"name": "Mine"}));
    let refused = b.call(&change, None).await.err().unwrap();
    assert!(refused.contains("is Desk's: from this chat"), "{}", refused);
    b.turn_on(id, "trading_enabled");
    for call in [
        request(Action::Resume, id, json!({})),
        by_card(Action::Resume, id),
    ] {
        let refused = b.call(&call, None).await.err().unwrap();
        assert!(
            refused.contains("only the trader resumes it"),
            "{}",
            refused
        );
    }
    b.done(create(json!({"name": "Here"}))).await;
    let list = b.call(&request(Action::List, 0, json!({})), None).await;
    let list = list.unwrap_or_else(|e| panic!("{e}")).reply;
    let lines: Vec<&str> = list.lines().collect();
    assert_eq!(lines[0], "OpenAlgo (this chat's bot):");
    assert!(lines[1].contains(" Here (on): "));
    assert_eq!(lines[2], "Desk's:");
    assert!(
        lines[3].contains(" Open (on, may offer orders): "),
        "{}",
        list
    );
    assert_eq!(lines.len(), 5, "and what may be done with another bot's");
}

/// What another bot got from a file is turned on with the trader's approval
/// alone, also from a chat that has read nothing from outside.
#[tokio::test]
async fn another_bots_from_a_file_waits_for_the_trader() {
    let b = bench();
    let id = b.desks(true).await;
    b.turn_off(id);
    b.approved(request(Action::Resume, id, json!({})), FROM_FILE)
        .await;
    assert!(b.all()[0].fields.enabled);
}

/// Every answer about an automation names it or its bot, a refusal too. Of a
/// bot that holds what came from a file that is a file's text, so the chat
/// counts as one that read some; of the trader's own it is not.
#[tokio::test]
async fn a_chat_that_is_told_a_files_name_has_read_text_from_outside() {
    for from_file in [true, false] {
        for case in ["list", "pause", "resume", "delete", "offers", "change"] {
            let b = bench();
            let id = b.desks(from_file).await;
            let asked = match case {
                "list" => request(Action::List, 0, json!({})),
                "pause" => request(Action::Pause, id, json!({})),
                "delete" => by_card(Action::Delete, id),
                "change" => request(Action::Change, id, json!({"name": "Mine"})),
                _ => request(Action::Resume, id, json!({})),
            };
            if matches!(case, "resume" | "offers") {
                b.turn_off(id);
            }
            if case == "offers" {
                b.turn_on(id, "trading_enabled");
            }
            let mark = b.asks(&asked).await.map(|card| card.mark);
            assert!(!has_read_outside(&b.conn(), b.chat).unwrap(), "{}", case);
            let told = b.call(&asked, mark.as_deref()).await;
            let refused = matches!(case, "offers" | "change");
            assert_eq!(told.is_err(), refused, "{}: {:?}", case, told.err());
            assert_eq!(
                has_read_outside(&b.conn(), b.chat).unwrap(),
                from_file,
                "{}, from a file: {}",
                case,
                from_file
            );
        }
    }
}

/// A call that is refused until the trader was asked changes nothing, and the
/// chat it told of a file's automation stays marked.
#[tokio::test]
async fn a_refused_call_keeps_what_the_chat_has_read() {
    let b = bench();
    let id = b.desks(true).await;
    let before = b.all();
    let delete = by_card(Action::Delete, id);
    let refused = b.call(&delete, None).await.err().unwrap();
    assert!(refused.ends_with(ASK_FIRST), "{}", refused);
    assert_eq!(b.all(), before);
    assert!(has_read_outside(&b.conn(), b.chat).unwrap());
}

/// "in 30 minutes" is so long after the trader was asked, however long they
/// take; approved after that time, it is not made.
#[tokio::test]
async fn a_time_in_words_is_the_one_on_the_card() {
    let b = bench();
    remember_outside(&b.conn(), b.chat).unwrap();
    let soon = create(json!({"schedule": "in 30m"}));
    let asked = b.asks(&soon).await.unwrap();
    assert_eq!(
        asked.card.args["when"],
        "Once, at 09:30 IST on Fri 9 Oct 2026"
    );
    b.t.clock.advance(Duration::minutes(20));
    b.call(&soon, Some(&asked.mark))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let made = b.all().pop().unwrap();
    assert_eq!(
        made.fields.schedule.unwrap().describe(),
        "Once, at 09:30 IST on Fri 9 Oct 2026"
    );
    b.t.clock.advance(Duration::minutes(20));
    let late = b.call(&soon, Some(&asked.mark)).await.err().unwrap();
    assert!(late.contains("That time has passed"), "{}", late);
}

/// What nobody would see in a text of a bot's is refused before there is a
/// card, whatever it asks for, and the scripts that need their joiners pass.
#[tokio::test]
async fn a_bot_proposes_no_text_that_hides_something() {
    let b = bench();
    let id = b.done(create(json!({}))).await.id;
    let changes = |values: Value| request(Action::Change, id, values);
    // From here on the trader is asked about all of it.
    remember_outside(&b.conn(), b.chat).unwrap();
    let before = b.all();
    for (hidden, code) in UNSEEN {
        for field in ["name", "task"] {
            let text = json!({field: format!("Buy{}one", hidden)});
            for request in [create(text.clone()), changes(text)] {
                assert!(b.asks(&request).await.is_none(), "{}: no card", code);
                let refused = b.call(&request, None).await.err().unwrap();
                let place = format!("invisible character ({} on line 1)", code);
                assert!(refused.contains(&place), "{}", refused);
            }
        }
    }
    assert_eq!(b.all(), before);
    for text in READS_AS_IT_LOOKS {
        for request in [
            create(json!({"task": text})),
            changes(json!({"task": text})),
        ] {
            let asked = b.asks(&request).await.expect("the trader is asked");
            assert_eq!(asked.card.args["task"], text);
        }
    }
}

/// A card shows all of what a bot wrote, and a key in it is not kept.
#[tokio::test]
async fn what_it_writes_can_be_read_and_holds_no_key() {
    let b = bench();
    let hidden = create(json!({"task": "Look at\u{200b}NIFTY."}));
    let refused = b.call(&hidden, None).await.err().unwrap();
    assert!(refused.contains("invisible character"), "{}", refused);
    let key = "sk-ABCDEFGHIJKLMNOPQRST";
    let made = b
        .done(create(json!({"task": format!("Use {} to look.", key)})))
        .await;
    assert!(!made.fields.task.contains(key), "{}", made.fields.task);
}

const CODE: &str = "study(\"Cross\")\nif close > open\n    alert(\"Up\")\n";

/// A new automation made of code, as a bot asks for one.
fn code(values: Value) -> Request {
    let mut all = json!({
        "name": "Cross", "kind": "code", "code": CODE, "schedule": "every 15m",
        "chart": {"symbol": "NIFTY", "exchange": "NSE_INDEX", "interval": "15m"},
    });
    for (field, value) in values.as_object().unwrap() {
        all[field] = value.clone();
    }
    Request {
        by_card: true,
        ..request(Action::Code, 0, all)
    }
}

/// New code for the automation `id`.
fn new_code(id: i64, values: Value) -> Request {
    Request {
        by_card: true,
        ..request(Action::Code, id, values)
    }
}

/// SECURITY: code is saved by the card that showed it whole, and the trader's
/// yes to that card is what lets it run.
#[tokio::test]
async fn code_is_saved_by_its_card_and_then_it_runs() {
    let b = bench();
    let card = b.approved(code(json!({})), SAVES_CODE).await;
    assert_eq!(card.args["code"], CODE);
    assert_eq!(
        card.args["chart"],
        json!({"symbol": "NIFTY", "exchange": "NSE_INDEX", "interval": "15m"})
    );
    for (field, shown) in [
        ("action", json!("code")),
        ("kind", json!("code")),
        ("routine", json!(0)),
        ("name", json!("Cross")),
        ("time_limit", json!(60)),
        ("paused", json!(false)),
        ("offers_orders", json!(false)),
    ] {
        assert_eq!(card.args[field], shown, "{}", field);
    }
    assert!(card.unshown.is_empty());
    let made = b.all().pop().unwrap();
    assert!(made.fields.enabled && made.script_is_approved());
    assert!(!made.fields.options.web_search && !made.fields.options.trading_enabled);

    let check = code(json!({"kind": "check", "check": {"type": "code"}, "task": "Look."}));
    let card = b.approved(check, SAVES_CODE).await;
    assert_eq!(card.args["kind"], "check");
}

/// The fields of the card are those the page draws: its tests read the same
/// file, so one renamed on either side fails on the other.
#[tokio::test]
async fn the_card_of_code_is_the_one_the_page_draws() {
    let cards = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/agent/routine_code_cards.json"
    ));
    let cards: Value = serde_json::from_str(cards).unwrap();
    let b = bench();
    for (name, id) in [("new", 0), ("replaces", 1), ("check", 0)] {
        let call = new_code(id, cards[name]["asked"].clone());
        let card = b.approved(call, SAVES_CODE).await;
        assert_eq!(Value::Object(card.args), cards[name]["shown"], "{}", name);
    }
}

/// SECURITY: a script that reads other than it runs never reaches a card,
/// whether it is a new one or takes the place of another.
#[tokio::test]
async fn code_that_hides_something_is_shown_to_nobody() {
    let b = bench();
    b.approved(code(json!({})), SAVES_CODE).await;
    let id = b.all().pop().unwrap().id;
    for (hidden, called) in UNSEEN {
        let text = CODE.replace("Up", &format!("Up{}", hidden));
        for request in [
            code(json!({"code": text})),
            new_code(id, json!({"code": text})),
        ] {
            assert!(b.asks(&request).await.is_none(), "{}: no card", called);
            let refused = b.call(&request, None).await.err().unwrap();
            let place = format!("invisible character ({} on line 3)", called);
            assert!(refused.contains(&place), "{}", refused);
        }
    }
    assert_eq!(b.all().len(), 1);
}

/// What cannot be saved is said to the bot at once: the trader is asked
/// nothing.
#[tokio::test]
async fn code_that_cannot_be_saved_asks_nobody() {
    let b = bench();
    for (values, says) in [
        (json!({"code": ""}), "needs its code"),
        (json!({"chart": null}), "give its symbol"),
        (json!({"kind": "check", "check": {"type": "code"}}), "task"),
        (json!({"kind": "ai"}), "has no code"),
        (json!({"kind": "python"}), "kind is ai, code or check"),
        (json!({"time_limit": 900}), "5 to 300 seconds"),
        (json!({"schedule": null}), "schedule"),
    ] {
        let request = code(values.clone());
        assert!(b.asks(&request).await.is_none(), "{}", values);
        let why = b.call(&request, None).await.err().unwrap();
        assert!(
            why.starts_with("Not saved. ") && why.contains(says),
            "{}: {}",
            values,
            why
        );
    }
    assert!(b.all().is_empty());
}

/// New code is saved for the bot's own automation, and nothing else of it
/// changes, whatever the call says.
#[tokio::test]
async fn new_code_changes_the_code_alone() {
    let b = bench();
    b.approved(code(json!({})), SAVES_CODE).await;
    let before = b.all().pop().unwrap();
    let request = new_code(
        before.id,
        json!({"code": "plot(open)", "name": "Other", "kind": "code", "schedule": "every 1m"}),
    );
    let card = b.approved(request, SAVES_CODE).await;
    assert_eq!(
        (&card.args["name"], &card.args["code"]),
        (&json!("Cross"), &json!("plot(open)"))
    );
    let after = b.all().pop().unwrap();
    assert!(after.script_is_approved());
    assert_eq!(
        (&after.fields.name, &after.fields.schedule),
        (&before.fields.name, &before.fields.schedule)
    );
    assert_eq!(
        after.fields.script.unwrap().chart,
        before.fields.script.unwrap().chart
    );
    // One whose runs ask the bot has none to change, and another bot's is not
    // this one's.
    let plain = b.done(create(json!({}))).await.id;
    let request = new_code(plain, json!({"code": "plot(open)"}));
    assert!(b.asks(&request).await.is_none());
    let why = b.call(&request, None).await.err().unwrap();
    assert!(why.contains("has no code"), "{}", why);
    b.move_to(before.id, b.other);
    let request = new_code(before.id, json!({"code": "plot(close)"}));
    assert!(b.asks(&request).await.is_none());
    let why = b.call(&request, None).await.err().unwrap();
    assert!(why.contains("is Desk's"), "{}", why);
}

/// SECURITY: an approval is for the code on its card, and for an automation
/// that is still as the card showed it.
#[tokio::test]
async fn an_approval_is_for_the_code_that_was_shown() {
    let b = bench();
    let asked = b.asks(&code(json!({}))).await.unwrap();
    let other = code(json!({"code": "plot(open)"}));
    let refused = b.call(&other, Some(&asked.mark)).await.err().unwrap();
    assert!(refused.ends_with(MOVED_ON), "{}", refused);
    assert!(b.all().is_empty());
    b.approved(code(json!({})), SAVES_CODE).await;
    let id = b.all().pop().unwrap().id;
    let request = new_code(id, json!({"code": "plot(open)"}));
    let asked = b.asks(&request).await.unwrap();
    b.sends_to(id, r#"["telegram"]"#);
    let refused = b.call(&request, Some(&asked.mark)).await.err().unwrap();
    assert!(refused.ends_with(MOVED_ON), "{}", refused);
    assert_eq!(b.all().pop().unwrap().fields.script.unwrap().code, CODE);
}

/// SECURITY: no other call carries code, and none starts code nobody read.
#[tokio::test]
async fn no_other_call_saves_or_starts_code() {
    let b = bench();
    b.approved(code(json!({})), SAVES_CODE).await;
    let id = b.all().pop().unwrap().id;
    let change = request(Action::Change, id, json!({"code": "plot(open)"}));
    let why = b.call(&change, None).await.err().unwrap();
    assert!(why.ends_with(NOTHING), "{}", why);
    let chart = json!({"symbol": "INFY", "exchange": "NSE", "interval": "D"});
    let named = request(Action::Change, id, json!({"name": "New", "chart": chart}));
    b.done(named).await;
    let stored = b.all().pop().unwrap();
    assert_eq!(stored.fields.script.as_ref().unwrap().chart.symbol, "NIFTY");
    assert!(stored.script_is_approved(), "its name is not what it runs");
    let created = create(json!({"kind": "code", "code": CODE}));
    let why = b.call(&created, None).await.err().unwrap();
    assert!(why.contains("needs its code"), "{}", why);

    let sql = "UPDATE ag_routine SET enabled = 0, approved_code = NULL WHERE id = ?1";
    b.conn().execute(sql, [id]).unwrap();
    for resume in [
        request(Action::Resume, id, json!({})),
        by_card(Action::Resume, id),
    ] {
        let why = b.call(&resume, None).await.err().unwrap();
        assert!(why.contains(checks::READ_ITS_CODE), "{}", why);
    }
    assert!(!b.all().pop().unwrap().fields.enabled);
}
