//! What happens to the trader's orders and positions, for the automations
//! that wait for it (the web's `routine_triggers.on_event`).
//!
//! - [`heard`]: an event of the bus as what an automation waits for.
//!   [`origin`]: whose the order is. **An automation never starts an
//!   automation**, and neither does any other order of the Agent's, nor one
//!   whose sender is not known.
//! - An event is only kept in memory until it is decided ([`Happenings`]):
//!   at most [`KEPT`], for at most [`KNOWN_WITHIN`]. What it starts is a row
//!   ([`super::calls`]).
//! - It is decided once ([`first_notice`]), whoever tells it and however
//!   often: a broker repeats its updates, also after a restart.
//! - While nobody is signed in nothing is kept, so nothing starts later from
//!   what happened then.
//!
//! [`first_notice`]: super::store::calls::first_notice

pub mod heard;
pub mod origin;
#[cfg(test)]
mod tests;

use super::store::calls::{self as rows, Delivery, NewCall};
use super::store::runs::Source;
use super::store::{self, Routine};
use super::triggers::On;
use super::{calls, running, switches};
use crate::agent::inbox::After;
use crate::agent::unattended::ties::account_now;
use crate::agent::watches::order_state::OrderState;
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use crate::events::bus::{Lane, Subscriber};
use crate::events::{Event, Topic};
use crate::services::account_service;
use crate::session::of_the_app;
use crate::state::AppState;
use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use heard::Happening;
use origin::Origin;
use parking_lot::Mutex;
use rusqlite::Connection;
use serde_json::json;
use std::collections::VecDeque;
use std::sync::{Arc, Weak};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

/// Events that wait to be decided.
const KEPT: usize = 500;
/// Whose an order is, is written down within this, or it is not known.
const KNOWN_WITHIN: Duration = Duration::minutes(5);
/// How often what is not decided yet is looked at again.
const LOOK_EVERY: std::time::Duration = std::time::Duration::from_secs(2);
/// A broker is asked about one order this often, and about so many at once.
const ASK_EVERY: Duration = Duration::seconds(30);
const ASKED_AT_ONCE: usize = 3;

/// What was heard.
#[derive(Debug, Clone, PartialEq)]
enum What {
    Happened(Happening),
    /// One fill of an order of this account, which says nothing of the order:
    /// its broker is asked how it stands.
    Filling {
        orderid: String,
        account: String,
        ask_at: DateTime<Utc>,
    },
}

#[derive(Debug, Clone, PartialEq)]
struct Heard {
    what: What,
    at: DateTime<Utc>,
}

/// The events that are not decided yet, owned by the Agent module.
#[derive(Default)]
pub struct Happenings {
    heard: Mutex<VecDeque<Heard>>,
    bell: Notify,
}

impl Happenings {
    fn keep(&self, new: impl IntoIterator<Item = Heard>) {
        let mut heard = self.heard.lock();
        for one in new {
            if let What::Filling { orderid, .. } = &one.what {
                let same = |kept: &Heard| matches!(&kept.what, What::Filling { orderid: other, .. } if other == orderid);
                if heard.iter().any(same) {
                    continue;
                }
            }
            heard.push_back(one);
            if heard.len() > KEPT {
                heard.pop_front();
                tracing::warn!("More than {} order events wait to be looked at: the oldest starts no automation", KEPT);
            }
        }
    }

    fn take(&self) -> Vec<Heard> {
        self.heard.lock().drain(..).collect()
    }

    fn is_waited_for(&self) -> bool {
        !self.heard.lock().is_empty()
    }

    fn hear(&self, app: &AppState, event: &Event) {
        if of_the_app(app).is_none() {
            return;
        }
        let (account, at) = (account_now(app), app.now());
        let what = match (event, account) {
            (Event::OrderUpdate(update), Some(account))
                if update.fill_only && update.mode != "analyze" && !update.orderid.is_empty() =>
            {
                What::Filling {
                    orderid: update.orderid.clone(),
                    account,
                    ask_at: at,
                }
            }
            (event, account) => match heard::of_event(event, account.as_deref(), at) {
                Some(happening) => What::Happened(happening),
                None => return,
            },
        };
        self.keep([Heard { what, at }]);
        self.bell.notify_one();
    }
}

struct Listener(Weak<AppState>);

#[async_trait]
impl Subscriber for Listener {
    fn name(&self) -> &'static str {
        "AgentAutomations"
    }

    fn topics(&self) -> Vec<Topic> {
        vec![
            Topic::OrderPlaced,
            Topic::OrderUpdate,
            Topic::PositionClosed,
        ]
    }

    async fn handle(&self, event: Arc<Event>) {
        if let Some(app) = self.0.upgrade() {
            app.agent.happenings().hear(&app, &event);
        }
    }
}

/// Start listening, once, at startup. The task is the app's and ends with
/// it.
pub fn start(app: &Arc<AppState>) {
    let me = Arc::downgrade(app);
    app.bus
        .subscribe(Arc::new(Listener(me.clone())), Lane::Critical);
    let (happenings, quit) = (app.agent.happenings().clone(), app.shutdown.clone());
    app.spawn(run(me, happenings, quit));
}

async fn run(app: Weak<AppState>, happenings: Arc<Happenings>, quit: CancellationToken) {
    loop {
        tokio::select! {
            _ = quit.cancelled() => return,
            _ = happenings.bell.notified() => {}
            _ = tokio::time::sleep(LOOK_EVERY), if happenings.is_waited_for() => {}
        }
        let Some(app) = app.upgrade() else { return };
        tokio::select! {
            _ = quit.cancelled() => return,
            _ = look(&app, &happenings) => {}
        }
    }
}

/// Decide what can be decided now; the rest is kept.
async fn look(app: &Arc<AppState>, happenings: &Happenings) {
    let heard = happenings.take();
    let Some((_, user)) = of_the_app(app) else {
        return;
    };
    let heard = ask_the_broker(app, &user, heard).await;
    let kept = heard.clone();
    let decided = app.blocking(move |ctx| Ok(decide_all(ctx, &user, heard)));
    match decided.await {
        Ok((later, told)) => {
            happenings.keep(later);
            if let Some(told) = told {
                calls::tell(app, told);
            }
        }
        Err(e) => {
            tracing::error!("What happened to an order could not be looked at: {}", e);
            happenings.keep(kept.into_iter().filter(|one| !is_old(one, app.now())));
        }
    }
}

fn is_old(heard: &Heard, now: DateTime<Utc>) -> bool {
    now - heard.at > KNOWN_WITHIN
}

/// Turn what is known only as a fill into how the order ended, by asking its
/// broker; asked only while an automation waits for it.
async fn ask_the_broker(app: &Arc<AppState>, user: &str, heard: Vec<Heard>) -> Vec<Heard> {
    let filling = |one: &Heard| matches!(one.what, What::Filling { .. });
    if !heard.iter().any(filling) {
        return heard;
    }
    let (owner, now) = (user.to_string(), app.now());
    let waits = app.blocking(move |ctx| {
        let routines = store::of_events(&*ctx.sqlite.conn()?, &owner)?;
        let filled = |r: &Routine| {
            r.fields
                .event
                .as_ref()
                .is_some_and(|e| e.on == On::OrderFilled)
        };
        Ok(routines.iter().any(filled))
    });
    let waits = waits.await.unwrap_or_default();
    let (mut after, mut asked) = (Vec::new(), 0);
    for one in heard {
        let What::Filling {
            orderid,
            account,
            ask_at,
        } = &one.what
        else {
            after.push(one);
            continue;
        };
        if !waits || is_old(&one, now) {
            continue;
        }
        if *ask_at > now || asked == ASKED_AT_ONCE {
            after.push(one);
            continue;
        }
        asked += 1;
        let state = how_it_stands(app, orderid, account).await;
        let what = match state.and_then(|s| heard::of_state(orderid, &s, account, one.at)) {
            Some(happening) => What::Happened(happening),
            None => What::Filling {
                orderid: orderid.clone(),
                account: account.clone(),
                ask_at: now + ASK_EVERY,
            },
        };
        after.push(Heard { what, at: one.at });
    }
    after
}

/// How an order of `account` stands at its broker; none when it does not say,
/// or is not the account that is connected.
async fn how_it_stands(app: &Arc<AppState>, orderid: &str, account: &str) -> Option<OrderState> {
    let is_it = || account_now(app).as_deref() == Some(account);
    if !is_it() {
        return None;
    }
    let told = account_service::order_status(app, &json!({"orderid": orderid})).await;
    let known = told.status == 200 && told.body["mode"] != "analyze" && is_it();
    known.then(|| OrderState::of_row(&told.body["data"]))
}

/// What is left to look at again, and what to tell when a run was admitted
/// or skipped.
fn decide_all(ctx: &AppState, user: &str, heard: Vec<Heard>) -> (Vec<Heard>, Option<After>) {
    let (mut later, mut told) = (Vec::new(), None::<After>);
    for one in heard {
        let What::Happened(happening) = &one.what else {
            later.push(one);
            continue;
        };
        match decide(ctx, user, happening) {
            Ok(Decided::Later) => later.push(one),
            Ok(Decided::Nothing) => {}
            Ok(Decided::Started(new)) => told = Some(told.unwrap_or_default().and(new)),
            Err(e) => {
                tracing::error!("Whether an order starts an automation is not known: {}", e);
                if !is_old(&one, ctx.now()) {
                    later.push(one);
                }
            }
        }
    }
    (later, told)
}

/// What came of an event.
enum Decided {
    /// Whose the order is, is not written yet.
    Later,
    Nothing,
    /// An automation has a run of it, or a row that says why not.
    Started(After),
}

/// Whether an automation waits for this, and did when it happened.
fn is_for(routine: &Routine, happening: &Happening) -> bool {
    let on = happening.on;
    routine.created_at < happening.at
        && running::still_due(routine, happening.at)
        && routine.fields.event.as_ref().is_some_and(|event| {
            event.on == on && (event.symbol.is_empty() || event.symbol == happening.symbol)
        })
}

/// The automations that are to run for this, as they are now.
fn waiting(conn: &Connection, user: &str, happening: &Happening) -> Result<Vec<Routine>> {
    let mut found = Vec::new();
    for routine in store::of_events(conn, user)? {
        if is_for(&routine, happening) && switches::may_run(conn, routine.owner.bot)? {
            found.push(routine);
        }
    }
    Ok(found)
}

fn decide(ctx: &AppState, user: &str, happening: &Happening) -> Result<Decided> {
    let waits = {
        let conn = ctx.sqlite.conn()?;
        if rows::noticed(&conn, &happening.key)? {
            return Ok(Decided::Nothing);
        }
        !waiting(&conn, user, happening)?.is_empty()
    };
    let now = ctx.now();
    let traders = waits
        && match origin::of(ctx, happening)? {
            Origin::Traders => true,
            Origin::NotWritten if now - happening.at <= KNOWN_WITHIN => return Ok(Decided::Later),
            Origin::Agents | Origin::NotWritten => false,
        };
    let conn = ctx.sqlite.conn()?;
    let tx = write_transaction(&conn)?;
    let first = rows::first_notice(&tx, &happening.key, now)?;
    let (mut any, mut told) = (false, After::default());
    if first && traders {
        let delivery = Delivery::Named(happening.key.clone());
        for routine in waiting(&tx, user, happening)? {
            let call = NewCall {
                source: Source::Event,
                delivery: &delivery,
                said: &happening.said,
            };
            let (_, new) = calls::admit(&tx, &routine, call, now)?;
            (any, told) = (true, told.and(new));
        }
    }
    tx.commit()?;
    Ok(if any {
        Decided::Started(told)
    } else {
        Decided::Nothing
    })
}
