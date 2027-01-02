//! A name for a skill whose own is taken.

use crate::agent::skills::registry::MAX_NAME_CHARS;
use crate::agent::transfer::package::{Checked, Stop};

/// `name`, or the first of `name-2`, `name-3` and on that is free.
pub fn free_name(name: &str, is_free: impl Fn(&str) -> bool) -> Checked<String> {
    // Room for the longest number. A skill's name is ASCII.
    let short = name.get(..MAX_NAME_CHARS - 4).unwrap_or(name);
    let short = short.trim_end_matches('-');
    let numbered = (2..1000).map(|n| format!("{}-{}", short, n));
    std::iter::once(name.to_string())
        .chain(numbered)
        .find(|candidate| is_free(candidate))
        .ok_or_else(|| Stop::refused(format!("No free name was left for the skill {}.", name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_taken_name_gets_the_next_free_number_within_a_names_length() {
        let taken = ["plan", "plan-2"];
        let free = |name: &str| !taken.contains(&name);
        assert_eq!(free_name("scan", free).unwrap(), "scan");
        assert_eq!(free_name("plan", free).unwrap(), "plan-3");
        let long = "a".repeat(MAX_NAME_CHARS);
        let next = free_name(&long, |name| name != long).unwrap();
        assert!(next.ends_with("a-2") && next.len() < MAX_NAME_CHARS);
        assert!(free_name("plan", |_| false).is_err());
    }
}
