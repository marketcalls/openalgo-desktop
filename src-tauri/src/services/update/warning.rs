//! The confirmation the trader reads before a restart: every Live item
//! named in trading terms, or the lighter sandbox-only notice.

use super::activity::Activity;
use serde::Serialize;

/// The confirmation the trader is asked for before a restart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Warning {
    /// `live` (Live trading would go unwatched), `sandbox` (only sandbox
    /// activity pauses) or `waiting` (nothing is open: automations run or are
    /// due, or something waits for an alert or a set time).
    pub level: &'static str,
    pub title: String,
    pub intro: String,
    pub items: Vec<String>,
    pub advice: String,
}

/// The words that change with what ends OpenAlgo for a while.
struct Wording {
    /// When a paused OpenScript run can be started again.
    resume: &'static str,
    /// When to check what OpenAlgo could not read.
    before: &'static str,
    live_intro: &'static str,
    live_advice: &'static str,
    sandbox_intro: &'static str,
    waiting: Waiting,
    /// Whether the automations due within minutes are counted; a quit names
    /// every one that is on.
    counts_due: bool,
    /// Said last, whatever runs.
    closing_note: Option<&'static str>,
}

/// Said where nothing OpenAlgo watches is open.
struct Waiting {
    title: &'static str,
    intro: &'static str,
    advice: &'static str,
}

/// An update's restart.
const UPDATE: Wording = Wording {
    resume: "after the update",
    before: "before you update",
    live_intro: "Updating restarts OpenAlgo. Until it opens again (usually within a minute) and you sign in, nothing watches your Live trades:",
    live_advice: "Update now only if that is acceptable. Otherwise choose Later and update after the market closes.",
    sandbox_intro: "Updating restarts OpenAlgo. Your sandbox activity pauses until it opens again:",
    waiting: Waiting {
        title: "Automations are running or due",
        intro: "Updating restarts OpenAlgo. Until it opens again (usually within a minute) and you sign in, no automation runs:",
        advice: "Update now if these can wait. Otherwise choose Later.",
    },
    counts_due: true,
    closing_note: None,
};

/// Quitting (ARCH-03). The keys are wiped at quit (KEY-01), so nothing
/// that signs its requests is served until the next sign-in.
const QUIT: Wording = Wording {
    resume: "after you open OpenAlgo again",
    before: "before you quit",
    live_intro: "Quitting closes OpenAlgo. Until you open it again and sign in, nothing watches your Live trades:",
    live_advice: "Quit now only if that is acceptable. Otherwise keep OpenAlgo open.",
    sandbox_intro: "Quitting closes OpenAlgo. Your sandbox activity pauses until you open it again:",
    waiting: Waiting {
        title: "Work is waiting for alerts or set times",
        intro: "Quitting closes OpenAlgo. Nothing it watches is open now, but until you open it again and sign in:",
        advice: "Quit now if these can wait. Otherwise keep OpenAlgo open.",
    },
    counts_due: false,
    closing_note: Some("OpenAlgo locks its keys when it closes: orders and data requests from your API clients, AI clients and webhook alerts (TradingView, Chartink and others) are refused until you open OpenAlgo and sign in again."),
};

impl Warning {
    /// The warning as the text of a native dialog: the introduction, one
    /// line per item, then the advice.
    pub fn dialog_text(&self) -> String {
        let items: Vec<String> = self.items.iter().map(|i| format!("- {}", i)).collect();
        format!("{}\n\n{}\n\n{}", self.intro, items.join("\n"), self.advice)
    }
}

impl Activity {
    /// What the trader is told before a restart, or `None` when nothing
    /// runs. `broker` is the logged-in broker's display name.
    pub fn warning(&self, broker: Option<&str>) -> Option<Warning> {
        self.warning_in(&UPDATE, broker, Vec::new())
    }

    /// What the trader is told before quitting, or `None` when nothing runs
    /// and nothing waits. `waiting` names what waits for an alert or a
    /// schedule while OpenAlgo is closed (`services::lifecycle::quit`).
    pub fn quit_warning(&self, broker: Option<&str>, waiting: Vec<String>) -> Option<Warning> {
        self.warning_in(&QUIT, broker, waiting)
    }

    /// The warning in `words`, or `None` when nothing runs and nothing
    /// waits.
    fn warning_in(
        &self,
        words: &Wording,
        broker: Option<&str>,
        waiting: Vec<String>,
    ) -> Option<Warning> {
        if self.is_quiet() && waiting.is_empty() {
            return None;
        }
        let sandbox = self.sandbox_items(words);
        let mut warning = if self.has_live() {
            let mut items = self.live_items(words, broker);
            if !sandbox.is_empty() {
                items.push(format!(
                    "Sandbox: {}. Nothing there is sent to your broker.",
                    join_list(&sandbox)
                ));
            }
            live_warning(words, items)
        } else if self.has_sandbox() {
            sandbox_warning(words, sandbox)
        } else {
            waiting_warning(&words.waiting)
        };
        warning.items.extend(self.automation_items(words));
        warning.items.extend(waiting);
        warning.items.extend(words.closing_note.map(String::from));
        Some(warning)
    }

    /// The Agent's automations a restart stops, and those it may make miss a
    /// time.
    fn automation_items(&self, words: &Wording) -> Vec<String> {
        let mut items = Vec::new();
        let n = self.automations_running;
        if n > 0 {
            items.push(format!(
                "{} running. {} when OpenAlgo closes and {} not started again.",
                count(n, "automation is", "automations are"),
                pick(n, "It stops", "They stop"),
                pick(n, "is", "are"),
            ));
        }
        let n = self.automations_due;
        if n > 0 && words.counts_due {
            items.push(format!(
                "{} due in the next 10 minutes. A time that passes while OpenAlgo is closed is missed.",
                count(n, "automation is", "automations are"),
            ));
        }
        items
    }

    /// One sentence per kind of Live work a restart leaves unwatched.
    fn live_items(&self, words: &Wording, broker: Option<&str>) -> Vec<String> {
        let at = broker.map(|b| format!(" at {}", b)).unwrap_or_default();
        let mut items = Vec::new();
        let n = self.live_strategies;
        if n > 0 {
            items.push(format!(
                "{}. {} not checked until OpenAlgo opens again; then {} resume.",
                count(n, "running Live strategy", "running Live strategies"),
                pick(
                    n,
                    "Its stops, targets and exits are",
                    "Their stops, targets and exits are"
                ),
                pick(n, "it will", "they will"),
            ));
        }
        let n = self.live_openscript_runs;
        if n > 0 {
            items.push(format!(
                "{}. {} paused when OpenAlgo closes; start {} again {}.",
                count(
                    n,
                    "running Live OpenScript run",
                    "running Live OpenScript runs"
                ),
                pick(n, "It is", "They are"),
                pick(n, "it", "them"),
                words.resume,
            ));
        }
        let n = self.live_scalping_stops;
        if n > 0 {
            items.push(format!(
                "{}. They are not checked until OpenAlgo opens again.",
                count(
                    n,
                    "Live position with a scalping stop or target",
                    "Live positions with a scalping stop or target"
                ),
            ));
        }
        items.extend(self.flow_item());
        items.extend(self.order_items(words, &at));
        if self.checks_failed {
            items.push(format!(
                "OpenAlgo could not check everything that is running. Check your strategies and positions {}.",
                words.before
            ));
        }
        items
    }

    /// Flow workflow runs in progress: stopped when OpenAlgo closes.
    fn flow_item(&self) -> Option<String> {
        let n = self.live_flow_runs;
        (n > 0).then(|| {
            format!(
                "{} in progress. {} when OpenAlgo closes; an order {} already sent stays at your broker.",
                count(n, "Flow workflow run", "Flow workflow runs"),
                pick(n, "It stops", "They stop"),
                pick(n, "it", "they"),
            )
        })
    }

    /// Orders at the broker: open ones, an unreadable book, and placements
    /// whose outcome is not known yet.
    fn order_items(&self, words: &Wording, at: &str) -> Vec<String> {
        let mut items = Vec::new();
        let n = self.live_open_orders;
        if n > 0 {
            items.push(format!(
                "{}{}. {} at your broker; OpenAlgo follows {} again once it opens.",
                count(n, "open order", "open orders"),
                at,
                pick(n, "It stays", "They stay"),
                pick(n, "it", "them"),
            ));
        }
        if self.live_orders_unknown {
            items.push(format!(
                "OpenAlgo could not read your open orders{}. Check your order book {}.",
                at, words.before
            ));
        }
        let n = self.unsettled_orders;
        if n > 0 {
            items.push(format!(
                "{}. OpenAlgo settles {} from your broker's order book once it opens again.",
                count(
                    n,
                    "order whose outcome is not known yet",
                    "orders whose outcome is not known yet"
                ),
                pick(n, "it", "them"),
            ));
        }
        items
    }

    /// The sandbox work a restart pauses, as list entries.
    fn sandbox_items(&self, words: &Wording) -> Vec<String> {
        let mut items = Vec::new();
        if self.sandbox_strategies > 0 {
            items.push(count(
                self.sandbox_strategies,
                "sandbox strategy",
                "sandbox strategies",
            ));
        }
        let n = self.sandbox_openscript_runs;
        if n > 0 {
            items.push(format!(
                "{} (paused; start {} again {})",
                count(n, "sandbox OpenScript run", "sandbox OpenScript runs"),
                pick(n, "it", "them"),
                words.resume,
            ));
        }
        if self.sandbox_scalping_stops > 0 {
            items.push(count(
                self.sandbox_scalping_stops,
                "sandbox position with a scalping stop or target",
                "sandbox positions with a scalping stop or target",
            ));
        }
        if self.sandbox_open_orders > 0 {
            items.push(count(
                self.sandbox_open_orders,
                "open sandbox order",
                "open sandbox orders",
            ));
        }
        let n = self.sandbox_flow_runs;
        if n > 0 {
            items.push(format!(
                "{} (stopped when OpenAlgo closes)",
                count(
                    n,
                    "Flow workflow run in analyzer mode",
                    "Flow workflow runs in analyzer mode"
                ),
            ));
        }
        items
    }
}

fn live_warning(words: &Wording, items: Vec<String>) -> Warning {
    Warning {
        level: "live",
        title: "Live trading is running".into(),
        intro: words.live_intro.into(),
        items,
        advice: words.live_advice.into(),
    }
}

fn sandbox_warning(words: &Wording, sandbox: Vec<String>) -> Warning {
    Warning {
        level: "sandbox",
        title: "Sandbox activity is running".into(),
        intro: words.sandbox_intro.into(),
        items: sandbox
            .into_iter()
            .map(|s| format!("{}.", capitalise(&s)))
            .collect(),
        advice: "Nothing is sent to your broker. Sandbox orders and positions are kept.".into(),
    }
}

/// Nothing OpenAlgo watches is open, but automations run, or strategies and
/// automations wait for alerts or set times.
fn waiting_warning(words: &Waiting) -> Warning {
    Warning {
        level: "waiting",
        title: words.title.into(),
        intro: words.intro.into(),
        items: Vec::new(),
        advice: words.advice.into(),
    }
}

/// "1 open order", "3 open orders".
fn count(n: u32, one: &str, many: &str) -> String {
    format!("{} {}", n, pick(n, one, many))
}

/// The singular or plural wording for `n`.
fn pick<'a>(n: u32, one: &'a str, many: &'a str) -> &'a str {
    if n == 1 {
        one
    } else {
        many
    }
}

fn join_list(items: &[String]) -> String {
    match items.len() {
        0 => String::new(),
        1 => items[0].clone(),
        n => format!("{} and {}", items[..n - 1].join(", "), items[n - 1]),
    }
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flow_runs_are_named_in_a_traders_words() {
        let live = Activity {
            live_flow_runs: 2,
            ..Default::default()
        };
        assert_eq!(
            live.warning(None).unwrap().items,
            vec!["2 Flow workflow runs in progress. They stop when OpenAlgo closes; an order they already sent stays at your broker."]
        );
        let sandbox = Activity {
            sandbox_flow_runs: 1,
            ..Default::default()
        };
        let w = sandbox.warning(None).unwrap();
        assert_eq!(w.level, "sandbox");
        assert_eq!(
            w.items,
            vec!["1 Flow workflow run in analyzer mode (stopped when OpenAlgo closes)."]
        );
    }

    #[test]
    fn a_live_warning_names_every_item_in_a_traders_words() {
        let a = Activity {
            live_strategies: 2,
            live_openscript_runs: 1,
            live_scalping_stops: 1,
            live_open_orders: 3,
            sandbox_open_orders: 2,
            ..Default::default()
        };
        let w = a.warning(Some("Zerodha")).unwrap();
        assert_eq!(w.level, "live");
        assert_eq!(w.title, "Live trading is running");
        assert_eq!(
            w.items,
            vec![
                "2 running Live strategies. Their stops, targets and exits are not checked until OpenAlgo opens again; then they will resume.",
                "1 running Live OpenScript run. It is paused when OpenAlgo closes; start it again after the update.",
                "1 Live position with a scalping stop or target. They are not checked until OpenAlgo opens again.",
                "3 open orders at Zerodha. They stay at your broker; OpenAlgo follows them again once it opens.",
                "Sandbox: 2 open sandbox orders. Nothing there is sent to your broker.",
            ]
        );
        let unknown = Activity {
            live_orders_unknown: true,
            ..Default::default()
        };
        assert_eq!(
            unknown.warning(Some("Fyers")).unwrap().items,
            vec!["OpenAlgo could not read your open orders at Fyers. Check your order book before you update."]
        );
    }

    #[test]
    fn sandbox_only_activity_gets_the_lighter_warning() {
        let a = Activity {
            sandbox_strategies: 1,
            sandbox_openscript_runs: 2,
            sandbox_open_orders: 1,
            ..Default::default()
        };
        assert!(!a.has_live());
        let w = a.warning(None).unwrap();
        assert_eq!(w.level, "sandbox");
        assert_eq!(
            w.items,
            vec![
                "1 sandbox strategy.",
                "2 sandbox OpenScript runs (paused; start them again after the update).",
                "1 open sandbox order.",
            ]
        );
        assert!(w.advice.starts_with("Nothing is sent to your broker."));
        assert_eq!(Activity::default().warning(None), None);
    }

    /// ARCH-03: quitting names the same inventory as an update's restart,
    /// in quitting's words, and says that the keys lock until the next
    /// sign-in (KEY-01).
    #[test]
    fn the_quit_warning_names_what_stops_and_that_the_keys_lock() {
        let a = Activity {
            live_strategies: 1,
            live_openscript_runs: 2,
            live_open_orders: 1,
            checks_failed: true,
            sandbox_scalping_stops: 1,
            ..Default::default()
        };
        let w = a.quit_warning(Some("Zerodha"), Vec::new()).unwrap();
        assert_eq!(w.level, "live");
        assert!(w.intro.starts_with("Quitting closes OpenAlgo."));
        assert_eq!(
            w.items,
            vec![
                "1 running Live strategy. Its stops, targets and exits are not checked until OpenAlgo opens again; then it will resume.",
                "2 running Live OpenScript runs. They are paused when OpenAlgo closes; start them again after you open OpenAlgo again.",
                "1 open order at Zerodha. It stays at your broker; OpenAlgo follows it again once it opens.",
                "OpenAlgo could not check everything that is running. Check your strategies and positions before you quit.",
                "Sandbox: 1 sandbox position with a scalping stop or target. Nothing there is sent to your broker.",
                "OpenAlgo locks its keys when it closes: orders and data requests from your API clients, AI clients and webhook alerts (TradingView, Chartink and others) are refused until you open OpenAlgo and sign in again.",
            ]
        );
        let text = w.dialog_text();
        assert!(text.starts_with("Quitting closes OpenAlgo."));
        assert!(text.contains("\n- 1 running Live strategy."));
        assert!(text.ends_with("Otherwise keep OpenAlgo open."));

        let sandbox = Activity {
            sandbox_openscript_runs: 1,
            ..Default::default()
        };
        let w = sandbox.quit_warning(None, Vec::new()).unwrap();
        assert_eq!(w.level, "sandbox");
        assert_eq!(
            w.items[0],
            "1 sandbox OpenScript run (paused; start it again after you open OpenAlgo again)."
        );
        assert!(w.items[1].starts_with("OpenAlgo locks its keys when it closes"));
        assert_eq!(Activity::default().quit_warning(None, Vec::new()), None);
        // The update's restart is worded as before, without the note.
        assert!(a
            .warning(Some("Zerodha"))
            .unwrap()
            .items
            .iter()
            .all(|i| !i.contains("locks its keys")));
    }

    /// An automation places nothing by itself, so it is no Live trading; what
    /// it was doing ends with OpenAlgo all the same.
    #[test]
    fn automations_are_named_apart_from_live_trading() {
        let both = Activity {
            automations_running: 1,
            automations_due: 2,
            ..Default::default()
        };
        assert!(!both.is_quiet() && !both.has_live());
        let w = both.warning(None).unwrap();
        assert_eq!(
            (w.level, w.title.as_str()),
            ("waiting", "Automations are running or due")
        );
        assert_eq!(
            w.items,
            [
                "1 automation is running. It stops when OpenAlgo closes and is not started again.",
                "2 automations are due in the next 10 minutes. A time that passes while OpenAlgo is closed is missed.",
            ]
        );
        // A quit names each that is on, so those due are not counted again.
        let w = both.quit_warning(None, Vec::new()).unwrap();
        assert!(w.items[0].starts_with("1 automation is running."));
        assert!(w.items[1].starts_with("OpenAlgo locks its keys"));
        // One that was due and has begun is what the trader confirmed.
        let begun = Activity {
            automations_running: 2,
            automations_due: 1,
            ..both
        };
        assert!(begun.covered_by(&both));
        let more = Activity {
            automations_due: 3,
            ..both
        };
        assert!(!more.covered_by(&both));
    }

    /// What waits for an alert or a schedule is listed before the key
    /// note, and alone it still gets a warning (quitting only).
    #[test]
    fn the_quit_warning_lists_what_waits_for_alerts() {
        let waiting = vec![
            "Chartink alerts for Breakout are refused until you open OpenAlgo and sign in again."
                .to_string(),
        ];
        let w = Activity::default()
            .quit_warning(None, waiting.clone())
            .unwrap();
        assert_eq!(w.level, "waiting");
        assert_eq!(w.title, "Work is waiting for alerts or set times");
        assert_eq!(w.items[0], waiting[0]);
        assert!(w.items[1].starts_with("OpenAlgo locks its keys"));
        let live = Activity {
            live_scalping_stops: 1,
            ..Default::default()
        };
        let w = live.quit_warning(None, waiting.clone()).unwrap();
        assert_eq!(w.level, "live");
        assert_eq!(w.items.len(), 3);
        assert_eq!(w.items[1], waiting[0]);
    }
}
