"""Record what the web tells of a dashboard in a report as the desktop's contract fixture.

Runs the web's `services/agent/data_text.py` (through its `dashboard_text.py`)
over the programs below and its `shown_numbers.py` over the figures and
formats below, and writes
`src-tauri/tests/fixtures/agent/dashboard_texts.json`: per program what a
report says of it, and per format how each figure is written. The programs are
those of the web's `test/test_agent_reports.py` and some beside them;
`agent::data::dashboard` and `agent::data::shown` must write the same.

A program with `here` is one the desktop reads in another way: it says why,
and the desktop's test has its own text for it. Maps are not among them, as no
view of the desktop draws one. Every figure below is made up.

Usage, from the desktop repository root, with the web's own environment:

    /path/to/openalgo/.venv/bin/python -I -B scripts/agent/capture_web_dashboards.py \
        /path/to/openalgo --commit <sha>

Regenerate only from the web; never edit the fixture by hand.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import tempfile
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "src-tauri/tests/fixtures/agent/dashboard_texts.json"

QUERY = 'q = Query("positions", {}, {positions: []})'


def _one(card: str, *more: str) -> str:
    """A dashboard of the one card `card`."""
    lines = ("root = Dashboard([lead])", 'lead = Section("", [Row([c])])', f"c = {card}", *more)
    return "\n".join(lines)


def _now(part: str, *more: str) -> str:
    return _one(f'Card("Now", [{part}])', *more)


def _names(count: int) -> str:
    return ", ".join(f'"N{at}"' for at in range(count))


#: One card of each component that holds figures.
CARDS = {
    "leaderboard": 'Card("Top movers", [Leaderboard(["SBIN", "INFY"], [3.2, 2.9])])',
    "table": 'Card("Results", [Table([Column("Quarter", ["Q1", "Q2"]), '
    'Column("Revenue", [60583, 62613], "number")])])',
    "time series": 'Card("Revenue", [TimeSeries(["Q1", "Q2"], [Series("TCS", [1, 2]), '
    'Series("INFY", [3, 4])], "bar")])',
    "small multiples": 'Card("Revenue", [SmallMultiples(["Q1", "Q2"], [Series("", [1, null])])])',
    "key values": 'Card("Ratios", [KeyValues([KeyValue("P/E", 24.5), KeyValue("ROE", 18)])])',
    "goal": 'Card("Plan", [Goal("Revenue", 52, 60)])',
    "a goal without a target": 'Card("Plan", [Goal("Revenue", 52, null)])',
    "stat": 'Card("Employees", [Stat(601546, "number", 590000, "up", "FY26")])',
    "heatmap": 'Card("Margin", [Heatmap(["TCS", "TCS", "INFY"], ["Q1", "Q2", "Q1"], [24, 25, 21])])',
    "cohorts": 'Card("Retention", [Cohorts(["2024", "2024", "2025"], ["Month 0", "Month 1", '
    '"Month 0"], [100, 62, 100], [500, 500, 640])])',
    "status timeline": 'Card("Feeds", [StatusTimeline(["NSE", "BSE", "NSE"], '
    '["Mon", "Mon", "Tue"], ["good", "bad", "good"])])',
    "scatter": 'Card("Banks", [Scatter(["SBI"], [17], [1.4], "ROE", "Price-to-book")])',
    "scatter with sizes": 'Card("Banks", [Scatter(["SBI", "PNB"], [17, null], [1.4, 1], null, null, '
    '"percent", "multiplier", [25000, 5])])',
    "dumbbell": 'Card("Margin", [Dumbbell(["TCS"], [24], [25], null, "FY25", "FY26")])',
    "intervals": 'Card("Poll", [Intervals(["A", "B"], [40, 30], [36, null], [44, 35], "percent")])',
    "distribution": 'Card("Spread", [Distribution(["A"], [1], [2], [3.5], [5], [9])])',
    "flow": 'Card("Money", [Flow(["Sales"], ["Costs"], [5])])',
    "segmented bar": 'Card("Mix", [SegmentedBar(["A", "B"], [1, 3], "percent")])',
    "treemap": f'Card("Mix", [Treemap([{_names(9)}], [1, 2, 3, 4, 5, 6, 7, 8, 9])])',
}
#: What of a component the view shows, and what it works out.
SHOWN = {
    "waterfall": 'Waterfall(["Start", "Sales", "Costs", "Gross", "Tax"], [100, 20, -60, 0, -10], '
    '"number", "Net", "up", ["Gross"])',
    "ranking": 'Leaderboard(["A", "B", "C", "D"], [1, 3, 2, null], null, null, null, 2)',
    "parts": 'Donut(["A", "B", "C", "D", "E", "F", "G", "H", "I", "J"], [9, 8, 7, 6, 5, 4, 3, 2, 1, 0])',
    "table search": 'Table([Column("Symbol", ["SBIN", "TCS", "SBILIFE", "SBICARD"]), '
    'Column("Value", [10, 20, 30, 40], "number", null, null, null, "sum")], 2, true, $find)',
    "table search as shown": 'Table([Column("Symbol", ["A", "B", "C"]), Column("Price", '
    '[1200, 12400, 90], "number", {type: "currency", currency: "USD"})], 10, false, "$12,4")',
    "table groups": 'Table([Column("Sector", ["Bank", "IT", "Bank"]), Column("Return", [1, 2, 3], '
    '"delta", null, null, null, "average")], 10, true, "", "Sector")',
    "table cells": 'Table([Column("Symbol", ["A"]), Column("Tags", [["PSU", "Bank"]], "chip"), '
    'Column("Feeds", [["good", "bad"]], "states"), Column("Done", [40], "progress")])',
    "table short column": 'Table([Column("A", [1, 2]), Column("B", [1])])',
    "table without names": "Table([Column(null, [1, 2]), Column(null, [3, null])])",
    "a page of ten": f"Table([Column(\"N\", [{', '.join(str(at) for at in range(12))}])])",
    "flow": 'Flow(["Sales", "Costs", "Sales"], ["Costs", "Sales", "Tax"], [5, 4, 0])',
    "heatmap shares": 'Heatmap(["A", "A", "B"], ["Q1", "Q2", "Q1"], [1, 3, 4], null, true, null, "row")',
    "heatmap shares of all": 'Heatmap(["A", "A", "B"], ["Q1", "Q2", "Q1"], [1, null, 4], null, true, '
    'null, "total")',
    "cohort people": 'Cohorts(["2024", "2024"], ["Month 0", "Month 1"], [100, 62.5], [500, 500], '
    'null, "people", true)',
    "forecast": 'TimeSeries(["FY25", "FY26", "FY27"], [Series("Sales", [1, 2, 3])], "line", '
    'null, null, null, null, null, null, "FY27")',
    "funnel segments": 'Funnel(["Seen", "Bought"], [10, 4], null, null, null, '
    '[Series("New", [6, 1]), Series("Old", [4, 3])])',
    "long waterfall": f'Waterfall([{_names(20)}], [{", ".join(["1"] * 20)}])',
}
#: What cannot be written as text, and is named.
NAMED = {
    "query": 'Card("P&L", [Leaderboard(q.positions.symbol, q.positions.pnl)])',
    "ragged grid": 'Card("Odd", [Heatmap(["A"], ["Q1"], [1, 2])])',
    "grid of lists": 'Card("Odd", [Heatmap(["A"], ["Q1"], [[1]])])',
    "ragged lists": 'Card("Odd", [Dumbbell(["A", "B"], [1, 2], [3])])',
    "column cycle": 'Card("Loop", [Table(rows)])\nrows = more\nmore = rows',
    "function": 'Card("Sorted", [Bars(@Sort(["A"], "a"), [Series("S", [1])])])',
    "drawing": 'Card("Drawn", [Table([Column("Trend", [[1, 2]], "sparkline")])])',
    "nothing above zero": 'Card("Empty", [Donut(["A", "B"], [0, -1])])',
    "no title": 'Card("", [TimeSeries(["A"], [Series("S", q.positions.pnl)])])',
    "choice": '$v == "a" ? Card("One", [Stat(1)]) : Card("Two", [Stat(2)])\n$v = "a"',
    "labels only": 'Card("Names", [Table([Column("Symbol", ["SBIN"]), Column("P&L", q.positions.pnl)])])',
    "search in dates": 'Card("Found", [Table([Column("Day", ["2026-05-14"]), Column("Close", [5])], '
    '10, false, "May")])',
    "a loop over a read": 'Card("Peers", [KeyValues(@Each(q.positions, "p", KeyValue(p.symbol, 5)))])',
}
#: Figures with a format of their own, one key value each.
FIGURES = [
    ("0.245", '"ratio"'),
    ("24.5", '"percent"'),
    ("64259", '{type: "number", suffix: " cr"}'),
    ("6425900", '{type: "currency", currency: "INR"}'),
    ("6425900", '{type: "currency", currency: "USD"}'),
    ("1250000", '"compact"'),
    ("22.45", '"multiplier"'),
    ("1.005", "null"),
    ("0.001", "null"),
    ("95", '"duration"'),
    ("null", '"percent"'),
]
#: Whole programs.
PROGRAMS = {
    "headline numbers": "\n".join(
        (
            "root = Dashboard([lead])",
            'lead = Section("", [Kpis([Kpi("Revenue", 63437, "number"), Kpi("Margin", 24.5, "percent")])])',
        )
    ),
    "a card in a circle": _one('Card("x", rows)', "rows = more", "more = rows"),
    **{
        f"a list inside a list of facts {at}": "\n".join(
            (
                "root = Dashboard([lead])",
                f'lead = Section("", [Kpis({facts})])',
                'inner = [Kpi("Branches", 7)]',
            )
        )
        for at, facts in enumerate(
            (
                '[[Kpi("Branches", 7)], Kpi("Staff", 51)]',
                '[inner, Kpi("Staff", 51)]',
                '[@Each([7], "r", Kpi("Branches", r)), Kpi("Staff", 51)]',
            ),
            1,
        )
    },
    "one odd card beside a good one": "\n".join(
        (
            "root = Dashboard([lead])",
            'lead = Section("", [Row([odd, good])])',
            'odd = Card("Odd", [Leaderboard(["A", "B"], [1])])',
            'good = Card("Good", [Leaderboard(["A"], [1])])',
        )
    ),
    "headline numbers of which some are read": "\n".join(
        (
            "root = Dashboard([lead])",
            'q = Query("quotes", {}, {quote: {}})',
            'lead = Section("Today", [Kpis([Kpi("LTP", q.quote.ltp), Kpi("Margin", 24.5, "percent", 22), '
            'Kpi("Sales", 60, null, null, null, null, Progress(80)), '
            'Kpi("Staff", 4, null, null, null, null, Split(["Desk", "Field"], [3, 1])), '
            'Kpi("Change", $p == "1D" ? 1 : 5)])])',
            '$p = "1D"',
        )
    ),
    "the small charts of headline numbers": "\n".join(
        (
            "root = Dashboard([lead])",
            'lead = Section("Desk", [Kpis([Kpi("Uptime", 99, "percent", null, null, null, '
            'States(["good", "bad", "good"])), Kpi("Mix", 10, null, null, null, null, '
            'Split(["A", "B", "C", "D", "E"], [5, 1, 1, 2, 1])), Kpi("None", null, null, null, null, null, '
            "Progress(5))])])",
        )
    ),
    "a line and a column that are read": "\n".join(
        (
            "root = Dashboard([lead])",
            'q = Query("quotes", {}, {quote: {}})',
            'lead = Section("", [Row([a, b])])',
            'a = Card("Lines", [Bars(["FY26"], [Series("Sales", [5]), Series("LTP", q.x)])])',
            'b = Card("Peers", [Table([Column("P/E", [22.5]), Column("Price", q.y)]), Leaderboard(q.a, q.b)])',
        )
    ),
    "lists read from written rows": "\n".join(
        (
            "root = Dashboard([lead])",
            'lead = Section("", [Kpis(@Each(rows, "r", Kpi(r.name, r.value))), Row([c])])',
            'rows = [{name: "P/E", value: 22.5}, {name: "ROE", value: 18}]',
            'd = {names: ["TCS"], margin: [24]}',
            'c = Card("Peers", [Leaderboard(rows.name, rows.value), Leaderboard(d.names, d.margin)])',
        )
    ),
    "entries of written rows": _now(
        'KeyValues([KeyValue(rows[1].name, rows[1].value), KeyValue("Rows", rows.length)])',
        'rows = [{name: "P/E", value: 22.5}, {name: "ROE", value: 18}]',
    ),
    "a sparse grid": _now(
        f"Heatmap([{_names(100)}], [{_names(100)}], [{', '.join(str(at) for at in range(100))}])"
    ),
    "a title over two tables and none over the next": "\n".join(
        (
            "root = Dashboard([a, b])",
            'a = Section("", [Row([Card("Ratios", [Leaderboard(["A"], [1]), Leaderboard(["B"], [2])])])])',
            'b = Section("", [Row([Card("Untabled", [t])]), Kpis([Kpi("Margin", 3)])])',
            't = Table([Column("Symbol", q.positions.symbol)])',
            QUERY,
        )
    ),
    "branches a written test picks": _one(
        'true ? Card("Picked", [Stat(1)]) : Card("Other", [Stat(2)])'
    ),
    "a name that reads as Markdown": _one(
        'Card("[a](https://x.example)", [KeyValues([KeyValue("<b>P|E</b>", 5)])])'
    ),
}
#: Programs the desktop tells in another way, and why.
HERE = {
    "a missing step": (
        _now('Waterfall(["Start", "Sales", "Costs"], [100, null, -60])'),
        "The web writes a missing step as +0. A figure that is missing stays missing.",
    ),
    "a total of missing figures": (
        _now(
            'Table([Column("A", ["x"]), Column("B", [null], "number", null, null, null, "sum"), '
            'Column("C", [1])], 10, true)'
        ),
        "The web writes the sum of no figure as 0. A figure that is missing stays missing.",
    ),
    "a bridge of missing figures": (
        _now('Waterfall(["Start", "Sales"], [null, null])'),
        "The web writes 0 for each, and for their total.",
    ),
}

#: Figures and formats, each figure with each format.
NUMBERS: list[Any] = [
    *(0, 1, -1, 0.001, -0.001, 0.004, 0.005, 0.0049, 0.009, 0.0499, 0.05, 0.09, 0.095, 0.1, 0.245),
    *(1.005, 1.5, 2.675, -2.675, 9.94, 9.95, 22.45, 24.5, 59.4, 59.5, 60, 95, 99.94, 99.95, 99.99),
    *(100, 999, 999.4, 999.95, 999.995, 1000, 1234.5, -1234.5, 3599.6, 3600, 9999, 12345.678),
    *(86399, 99999.5, 123456, 172799, 172800, 200000, 999949, 999950, 1000000, 1250000, 6425900),
    *(-6425900, 9999999, 10000000, 12345678.9, 999999999, 1000000000, 15000000000, 1234567890123),
    *(1e15, 1e-7, 1234567890123.45, None, "", "text", True, False),
]
FORMATS: list[Any] = [
    None,
    "number",
    "compact",
    "currency",
    "currency-compact",
    "currency-precise",
    "days",
    "duration",
    "ms",
    "multiplier",
    "percent",
    "ratio",
    "unknown",
    {"type": "currency", "currency": "INR"},
    {"type": "currency-precise", "currency": "inr"},
    {"type": "currency-compact", "currency": "INR", "decimals": 1},
    {"type": "currency", "currency": "JPY", "decimals": 2},
    {"type": "currency", "currency": "sek", "decimals": 1},
    {"type": "number", "decimals": 0},
    {"type": "number", "decimals": 3, "prefix": "~", "suffix": " cr"},
    {"type": "percent", "decimals": 2},
    {"type": "multiplier", "decimals": 2},
    {"type": "number", "suffix": " %"},
    {"suffix": "%"},
    {"type": "days", "decimals": -3},
]
#: Columns of figures, which share their decimals.
LISTS: list[list[Any]] = [
    [1, 2.5, 3.25],
    [1000, 2500000, 12],
    [0.04, 5, 0.2],
    [11.4, -0.25, 0.05, 0, None],
    [-3, "text", None, 2.75],
    [45, 3600, 90],
    [5],
    [],
]


def programs() -> list[dict[str, Any]]:
    named = {name: _one(card.split("\n")[0], *card.split("\n")[1:], QUERY) for name, card in NAMED.items()}
    found = '$find = "sbi"'
    told = [
        *(("card", name, _one(card)) for name, card in CARDS.items()),
        *(("shown", name, _now(part, found)) for name, part in SHOWN.items()),
        *(("named", name, text) for name, text in named.items()),
        *(
            ("figure", f"{value} as {fmt}", _now(f'KeyValues([KeyValue("Figure", {value}, {fmt})])'))
            for value, fmt in FIGURES
        ),
        *(("program", name, text) for name, text in PROGRAMS.items()),
    ]
    return [{"about": f"{kind}: {name}", "program": text} for kind, name, text in told] + [
        {"about": name, "program": text, "here": why} for name, (text, why) in HERE.items()
    ]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("web", type=Path)
    parser.add_argument("--commit", required=True, help="the web commit that is read")
    asked = parser.parse_args()
    sys.path.insert(0, str(asked.web.resolve()))
    os.chdir(tempfile.mkdtemp(prefix="capture-web-dashboards-"))
    from services.agent import data_text, shown_numbers  # noqa: PLC0415 - on the path only now

    line = lambda value: json.dumps(value, ensure_ascii=False, separators=(",", ":"))  # noqa: E731
    cases = [
        {**case, "texts": data_text.tables_drawn([{"type": "ui", "content": case["program"]}])}
        for case in programs()
    ]
    formats = [
        {"format": fmt, "texts": [shown_numbers.shown(number, fmt) for number in NUMBERS]}
        for fmt in FORMATS
    ]
    lists = [
        {
            "format": fmt,
            "values": values,
            "texts": shown_numbers.shown_list(values, fmt),
            "changes": shown_numbers.shown_changes(values, fmt),
        }
        for fmt in FORMATS
        for values in LISTS
    ]
    comment = (
        "Generated from the web's services/agent/dashboard_text.py and shown_numbers.py by "
        "scripts/agent/capture_web_dashboards.py. Never edit by hand."
    )
    blocks = [
        f'"_comment":{line(comment)}',
        f'"web_commit":{line(asked.commit)}',
        *(
            f'"{name}":[\n' + ",\n".join(line(one) for one in found) + "\n]"
            for name, found in (("programs", cases), ("formats", formats), ("lists", lists))
        ),
        f'"numbers":{line(NUMBERS)}',
    ]
    OUT.write_text("{" + ",\n".join(blocks) + "}\n", encoding="utf-8")


if __name__ == "__main__":
    main()
