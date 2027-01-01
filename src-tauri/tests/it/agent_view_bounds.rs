//! What checking a view the model wrote may ask of the machine.
//!
//! A program of a few thousand letters can stand for gigabytes, since a name
//! stands for its whole value wherever it is read. Each program here is
//! checked under a cap on its largest single allocation
//! (`alloc_support::capped_sync`), so a check that makes the value before it
//! counts it aborts the test instead of swapping the machine.

use crate::alloc_support::capped_sync;
use openalgo_desktop_lib::agent::openui::check;
use openalgo_desktop_lib::agent::openui::web_pages::WebPages;

/// An allocation above this fails. A quarter of what the smallest of these
/// programs would stand for.
const CAP: usize = 32 << 20;

/// What the longest program itself needs: its words and its tree.
const OWN: usize = 8 << 20;

const LONGEST: usize = 20_000;

const REUSED: &str = "it reuses its lists and names in too many places to check";

fn dashboard(parts: &str) -> String {
    format!("root = Dashboard([Section(\"\", [{parts}])])")
}

/// `first` put into `levels` loops, each over what the one around it drew
/// twice.
fn doubled(first: &str, levels: usize, drawn: &str) -> String {
    let mut program = format!("@Each([{first}], \"v0\", ");
    for level in 1..levels {
        program += &format!("@Each([v{0} + v{0}], \"v{level}\", ", level - 1);
    }
    program += &drawn.replace("LAST", &format!("v{}", levels - 1));
    program + &")".repeat(levels)
}

#[test]
fn a_program_that_stands_for_gigabytes_is_refused_before_they_are_made() {
    let text = format!("\"{}\"", "x".repeat(9_000));
    let wide = vec!["1"; 3_000].join(",");
    let plus = vec!["a"; 20].join(" + ");
    let programs = [
        // A text doubled 24 times.
        dashboard(&format!(
            "Kpis({})",
            doubled(&text, 24, "[Kpi(\"Promoters\", LAST)]")
        )),
        // The same under names: twenty times twenty times twenty.
        format!(
            "{}\na = {text}\nb = {plus}\nc = {}\nd = {}",
            dashboard("Kpis([Kpi(\"Promoters\", d)])"),
            plus.replace('a', "b"),
            plus.replace('a', "c")
        ),
        // A list of 3,000 drawn in 500 charts.
        format!(
            "{}\nl = [{wide}]\nc = @Each([{}], \"i\", TimeSeries(l, [Series(\"a\", l)], \"line\", \"percent\"))",
            dashboard("Row([Card(\"\", c)])"),
            vec!["1"; 500].join(",")
        ),
        // The text of a nested list, where the chart's format is a word.
        format!(
            "{}\na = {text}\nn = [[a, a], [a, [a, a]]]",
            dashboard("Row([Card(\"\", [TimeSeries([1], [Series(\"a\", [1])], \"line\", \"\" + n)])])")
        ),
        // A long key in each of 10,000 objects.
        format!(
            "{}\nk = @Each([{}], \"i\", @Each([1, 2, 3, 4, 5, 6, 7], \"j\", Kpi(\"a\", {{{text}: i}}.b)))",
            dashboard("Kpis(k)"),
            vec!["1"; 1_500].join(",")
        ),
    ];
    for program in &programs {
        let begins: String = program.chars().take(80).collect();
        let length = program.chars().count();
        assert!(length <= LONGEST, "{length}: {begins}");
        let (answer, largest) = capped_sync(CAP, || check(program, &WebPages::default()));
        let refused = answer.expect_err(&begins);
        assert_eq!(refused.reason, REUSED, "{begins}");
        assert!(largest < OWN, "{largest} bytes in one allocation: {begins}");
    }
}
