//! A schedule in words: `Weekdays at 09:20 IST, on trading days`.

use super::cron::{CronRule, Numbers};
use super::{digits, hhmm, phrases::ALL_DAY, Schedule, When, EVERY_DAY, WEEKDAYS};

const DAY_NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MONTH_NAMES: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
/// The most times or dates a cron line's description lists before it shows
/// the line instead.
const FEW: usize = 4;

/// The name of a number that counts from 1.
fn named(names: &[&'static str], number: u32) -> &'static str {
    let found = (1..).zip(names).find(|(at, _)| *at == number);
    found.map_or("", |(_, name)| name)
}

fn day_list(days: &Numbers) -> String {
    match digits(days).as_str() {
        EVERY_DAY => "every day".into(),
        WEEKDAYS => "weekdays".into(),
        _ => {
            let names: Vec<_> = days.iter().map(|day| named(&DAY_NAMES, *day)).collect();
            names.join(", ")
        }
    }
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

fn every(minutes: i64) -> String {
    match minutes {
        1 => "Every minute".into(),
        60 => "Every hour".into(),
        n if n % 60 == 0 => format!("Every {} hours", n / 60),
        n => format!("Every {} minutes", n),
    }
}

/// `a`, `a and b`, `a, b and c`.
fn and_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [before @ .., last] => format!("{} and {}", before.join(", "), last),
    }
}

/// The step of minutes that run evenly through every hour, such as `*/15`.
fn step_of(minutes: &Numbers) -> Option<u32> {
    let mut ordered = minutes.iter().copied();
    let (first, second) = (ordered.next()?, ordered.next()?);
    let step = second - first;
    let even = 60 % step == 0 && first < step;
    let all = (first..60).step_by(step as usize);
    (even && minutes.iter().copied().eq(all)).then_some(step)
}

/// The weekdays a cron line runs on, when they alone decide its days.
fn weekdays_alone(rule: &CronRule) -> Option<Numbers> {
    if !rule.every_month() {
        return None;
    }
    let every_date = rule.every_month_day();
    if !rule.both_days() && (every_date || rule.every_weekday()) {
        return Some((1..=7).collect());
    }
    (rule.both_days() && every_date).then(|| rule.weekdays.clone())
}

/// A few dates a cron line runs on: monthly, or yearly in one month.
fn dates(rule: &CronRule) -> Option<String> {
    let count = rule.month_days.len() + usize::from(rule.last_day);
    let by_date_alone = rule.both_days() && rule.every_weekday();
    if !by_date_alone || !(1..=FEW).contains(&count) {
        return None;
    }
    if rule.every_month() {
        let mut days: Vec<String> = rule.month_days.iter().map(u32::to_string).collect();
        if let Some(first) = days.first_mut() {
            *first = format!("day {}", first);
        }
        days.extend(rule.last_day.then(|| "the last day".to_string()));
        return Some(format!("Monthly on {}", and_list(&days)));
    }
    let month = rule.months.first().filter(|_| rule.months.len() == 1)?;
    let name = named(&MONTH_NAMES, *month);
    let on = rule.days_in(*month).into_iter();
    let mut days: Vec<String> = on.map(|day| format!("{} {}", day, name)).collect();
    days.extend(rule.last_day.then(|| format!("the last day of {}", name)));
    Some(format!("Yearly on {}", and_list(&days)))
}

fn cron(rule: &CronRule) -> String {
    let weekdays = weekdays_alone(rule);
    let times: Vec<String> = rule.times().into_iter().map(hhmm).collect();
    if let Some(days) = &weekdays {
        if rule.minutes.len() == 1 && times.len() <= FEW {
            return format!("{} at {} IST", capital(&day_list(days)), and_list(&times));
        }
        let hours = rule.hours.first().zip(rule.hours.last());
        let unbroken = hours.filter(|(from, to)| (**from..=**to).eq(rule.hours.iter().copied()));
        if let (Some(step), Some(_), [first, .., last]) =
            (step_of(&rule.minutes), unbroken, times.as_slice())
        {
            return format!(
                "{} from {} to {} IST, {}",
                every(i64::from(step)),
                first,
                last,
                day_list(days)
            );
        }
    }
    match (dates(rule), times.as_slice()) {
        (Some(dates), [at]) => format!("{} at {} IST", dates, at),
        _ => format!("Cron {}, in IST", rule.text),
    }
}

impl Schedule {
    /// What it is, in words.
    pub fn describe(&self) -> String {
        let mut text = match &self.when {
            When::Once(moment) => {
                return moment
                    .format("Once, at %H:%M IST on %a %-d %b %Y")
                    .to_string()
            }
            When::Daily { at, days } => {
                format!("{} at {} IST", capital(&day_list(days)), hhmm(*at))
            }
            When::Interval {
                at,
                until,
                every: step,
                days,
            } => {
                let (from, to) = (hhmm(*at), hhmm(*until));
                let window = if (from.as_str(), to.as_str()) == ALL_DAY {
                    ", all day".to_string()
                } else {
                    format!(" from {} to {} IST", from, to)
                };
                let on = if self.trading_days && days.len() == 7 {
                    String::new()
                } else {
                    format!(", {}", day_list(days))
                };
                format!("{}{}{}", every(*step), window, on)
            }
            When::Cron(rule) => cron(rule),
        };
        if self.trading_days {
            let by_date = matches!(&self.when, When::Cron(rule) if !rule.any_month_day);
            text.push_str(if by_date {
                ", skipped when the market is closed that day"
            } else {
                ", on trading days"
            });
        }
        match self.repeat {
            0 => {}
            1 => text.push_str(", stops after one run"),
            runs => text.push_str(&format!(", stops after {} runs", runs)),
        }
        text
    }
}
