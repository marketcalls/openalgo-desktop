//! A bot's automations and its price watches as the web writes them
//! (`_routine` and `_watches` of its `transfer/exporter.py`).
//!
//! SECURITY: the address an automation is called at is not kept here, and its
//! digest stays. Nor does a file say which alert channels one reports to,
//! whether it may offer orders, what it did or what its page read. Of a
//! watched page's address only its host goes: what follows may hold a key
//! ([`portable`]).

use super::bot::Learned;
use super::documents::{Automation, Looks, PriceWatch};
use crate::agent::bots::memory::notes::Forgotten;
use crate::agent::bots::memory::store as memory;
use crate::agent::bots::store::Owner;
use crate::agent::check_backs::store::Bots;
use crate::agent::check_backs::times::NOTE_CHARS;
use crate::agent::conversations::store::{iso, stamp};
use crate::agent::routines::checks::{NAME_CHARS, TASK_CHARS};
use crate::agent::routines::pages::Check;
use crate::agent::routines::schedule::Schedule;
use crate::agent::routines::script::CODE_CHARS;
use crate::agent::routines::store::{self as routines, Routine};
use crate::agent::transfer::address::portable;
use crate::agent::transfer::package::MAX_WATCHES;
use crate::agent::watches::store::{self as watches, Target, Watch};
use crate::error::Result;
use rusqlite::Connection;

/// How many automations of a bot name something it was asked to forget. They
/// go whole, as its skills do: one with a hole in its task does not do it.
pub fn naming_forgotten(conn: &Connection, owner: &Owner) -> Result<usize> {
    let forgotten = Forgotten::of(&memory::read(conn, owner)?);
    let all = routines::of_bot(conn, owner)?;
    let named = all.iter().filter(|routine| {
        let fields = &routine.fields;
        let code = fields.script.as_ref().map(|script| script.code.as_str());
        [Some(fields.name.as_str()), Some(&fields.task), code]
            .into_iter()
            .flatten()
            .any(|text| forgotten.named_in(text))
    });
    Ok(named.count())
}

impl Learned<'_> {
    pub fn automations(&self) -> Result<Vec<Automation>> {
        let all = routines::of_bot(self.conn, self.owner)?;
        Ok(all.iter().map(|routine| self.automation(routine)).collect())
    }

    fn automation(&self, routine: &Routine) -> Automation {
        let fields = &routine.fields;
        let page = match &fields.check {
            Some(Check::Url { url }) => Some(portable(url, self.masker)),
            _ => None,
        };
        let hidden = page.as_ref().is_some_and(|page| page.hidden);
        let by_code = fields.check == Some(Check::Code);
        let looks = Looks {
            kind: if by_code { "code" } else { "url" },
            url: page.map(|page| page.url),
        };
        let script = fields.script.as_ref();
        Automation {
            name: self.cut(&fields.name, NAME_CHARS),
            task: self.cut(&fields.task, TASK_CHARS),
            trigger: routine.trigger.as_str(),
            schedule: fields.schedule.as_ref().map(Schedule::to_json),
            event: fields.event.clone(),
            kind: fields.kind().as_str(),
            code: script.map(|script| self.cut(&script.code, CODE_CHARS)),
            chart: script.map(|script| script.chart.clone()),
            address_hidden: hidden,
            check: fields.check.is_some().then_some(looks),
            time_limit: script.and_then(|script| script.time_limit),
            ai_runs_per_day: fields.ai_runs_per_day,
            enabled: fields.enabled,
            web_search: fields.options.web_search,
            may_trade: false,
        }
    }

    /// Its watches for a price that are on. One on an order is of this
    /// account's order, and means nothing elsewhere.
    pub fn watches(&self) -> Result<Vec<PriceWatch>> {
        let forgotten = self.forgotten()?;
        let on = watches::on(self.conn, &self.owner.user, Bots::One(self.owner.bot))?;
        let prices = on.iter().filter_map(|watch| self.watch(watch, &forgotten));
        Ok(prices.take(MAX_WATCHES).collect())
    }

    fn watch(&self, watch: &Watch, forgotten: &Forgotten) -> Option<PriceWatch> {
        let Target::Price(level) = &watch.target else {
            return None;
        };
        Some(PriceWatch {
            symbol: watch.symbol.clone(),
            exchange: watch.exchange.clone(),
            condition: level.side(),
            level: level.price,
            // Without one the bot is told to look at it.
            note: match forgotten.named_in(&watch.note) {
                true => String::new(),
                false => self.cut(&watch.note, NOTE_CHARS),
            },
            expires_at: iso(&stamp(watch.expires_at)),
        })
    }
}
