"""Record what the web draws of many reads as the desktop's contract fixture.

Runs the web's `services/agent/data_table.py` and `data_shapes.py` over the
reads and cases below and writes
`src-tauri/tests/fixtures/agent/data_views.json`: per case the shape asked
for, the options, the time and the market's sessions, and the view the web
chose: its shape, its figures, its table and why it is a table.
`agent::data::shapes` must choose the same, field for field. Where the table is
written out, so is what `data_text.as_text` shows of it in a chat app and what
`as_markdown` writes of it into a report, which `agent::data::text` must write
the same. `reports` holds stored cards and views, each with what
`data_text.tables_drawn` writes of it, for `agent::data::drawn`.

The time and the market calendar are given per case, so nothing reads a clock
or a database. Every figure below is made up.

Usage, from the desktop repository root, with the web's own environment:

    /path/to/openalgo/.venv/bin/python -I -B scripts/agent/capture_web_views.py \
        /path/to/openalgo --commit <sha>

Regenerate only from the web; never edit the fixture by hand.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import tempfile
from datetime import date, datetime, timedelta, timezone
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "src-tauri/tests/fixtures/agent/data_views.json"
IST = timezone(timedelta(hours=5, minutes=30))
EVERY_SHAPE = (
    "auto",
    "ranking",
    "values",
    "change",
    "composition",
    "composition_over_time",
    "range",
    "meter",
    "series",
    "compare",
    "headline",
    "table",
)
#: A Wednesday afternoon, outside every session unless a case gives one.
NOW = datetime(2026, 12, 16, 11, 0, tzinfo=IST)


def _days(count: int, start: date, step: int = 1) -> list[str]:
    return [(start + timedelta(days=step * i)).isoformat() for i in range(count)]


def _candles(closes: list[float], start: int, step: int) -> dict[str, Any]:
    return {
        "status": "success",
        "data": [
            {
                "timestamp": start + i * step,
                "open": close - 1,
                "high": close + 2.5,
                "low": close - 2.25,
                "close": close,
                "volume": 1000 + 10 * i,
            }
            for i, close in enumerate(closes)
        ],
    }


def _epoch(*when: int) -> int:
    return int(datetime(*when, tzinfo=IST).timestamp())


#: The reads: what a tool answered, and the tool and its arguments where they
#: matter.
READS: dict[str, dict[str, Any]] = {
    "gainers": {
        "tool": "scan_symbols",
        "payload": {
            "status": "success",
            "data": [
                {"symbol": "SBIN", "ltp": 812.5, "change_pct": 2.4},
                {"symbol": "TCS", "ltp": 4100.0, "change_pct": -1.1},
                {"symbol": "INFY", "ltp": 1890, "change_pct": 0.6},
                {"symbol": "ITC", "ltp": 455.2, "change_pct": None},
                {"symbol": "LT", "ltp": 3600.0, "change_pct": 1.8},
            ],
        },
    },
    "one_figure": {
        "payload": [{"symbol": "A", "ltp": 10.5}, {"symbol": "B", "ltp": 30}, {"symbol": "C", "ltp": 20.25}],
    },
    "pnl": {
        "tool": "get_positions",
        "payload": {
            "data": [
                {"symbol": f"S{i}", "exchange": "NSE", "pnl": (i * 37 % 41 - 20) * 12.5}
                for i in range(30)
            ]
        },
    },
    "holders": {
        "payload": {
            "data": [
                {"category": "Promoters", "share_pct": 50.3},
                {"category": "FII", "share_pct": 22.1},
                {"category": "DII", "share_pct": 16.9},
                {"category": "Public", "share_pct": 10.7},
            ]
        },
    },
    "shares_off_100": {
        "payload": [{"sector": "Bank", "weight": 33.1}, {"sector": "IT", "weight": 12.45}],
    },
    "quote": {
        "tool": "get_quote",
        "arguments": {"symbol": "SBIN", "exchange": "NSE"},
        "payload": {"status": "success", "data": {"ltp": 812.5, "low": 800.0, "high": 830.0, "open": 805.0}},
    },
    "quotes": {
        "tool": "get_quotes",
        "payload": {
            "results": [
                {"symbol": "INFY", "exchange": "NSE", "data": {"ltp": 1520.5, "prev_close": 1510.0, "volume": 120000, "oi": None}},
                {"symbol": "TCS", "exchange": "NSE", "data": {"ltp": 4088.0, "prev_close": 4120.5, "volume": 90000, "oi": 0}},
                {"symbol": "NEW", "exchange": "NSE", "data": {"ltp": 99.0, "prev_close": 0, "volume": None}},
            ]
        },
    },
    "funds": {
        "tool": "get_funds",
        "payload": {"status": "success", "data": {"availablecash": "250000.00", "utiliseddebits": "12000.50"}},
    },
    "one_number": {"payload": {"status": "success", "max_pain": 24500}},
    "bare_number": {"payload": 42.5},
    "prose_row": {"payload": {"note": "nothing to draw"}},
    "orders": {
        "tool": "get_orderbook",
        "payload": {
            "orders": [
                {"orderid": "2401", "symbol": "SBIN", "price": "812.50", "quantity": "10", "timestamp": "16-Dec-2026 09:20:01"},
                {"orderid": "2402", "symbol": "INFY", "price": "1520.00", "quantity": "5", "timestamp": "16-Dec-2026 09:21:40"},
            ]
        },
    },
    "chain": {
        "tool": "get_option_chain",
        "arguments": {"underlying": "NIFTY", "exchange": "NFO"},
        "payload": {
            "underlying": "NIFTY",
            "strikes_omitted": 0,
            "chain": [
                {"strike": 24000.0, "ce": {"ltp": 120.5, "oi": 5000}, "pe": {"ltp": 80.25, "oi": 9000}},
                {"strike": 24100.0, "ce": {"ltp": 70.0, "oi": 7000}, "pe": {"ltp": 130.0, "oi": 4000}},
                {"strike": 24200.0, "ce": {"ltp": 38.5, "oi": 11000}, "pe": {"ltp": 198.0, "oi": 1000}},
                {"strike": 24300.0, "ce": {"ltp": 19.0, "oi": 6500}, "pe": {"ltp": 276.0, "oi": 500}},
                {"strike": 24400.0, "ce": {"ltp": 9.25, "oi": 2500}, "pe": {"ltp": 365.0, "oi": 250}},
            ],
        },
    },
    "low_high": {
        "payload": [
            {"symbol": "A", "low": 90.0, "high": 110.0},
            {"symbol": "B", "low": 50.0, "high": 120.5},
            {"symbol": "C", "low": None, "high": 80.0},
        ]
    },
    "low_high_close": {
        "payload": [{"symbol": "MRF", "low": 140000.0, "high": 141000.0}, {"symbol": "IDEA", "low": 7.5, "high": 8.0}]
    },
    "history": {
        "tool": "get_history",
        "arguments": {"symbol": "INFY", "exchange": "NSE", "interval": "D"},
        "payload": _candles([1500.0, 1512.5, 1498.0, 1530.25, 1541.0], _epoch(2026, 12, 10), 86_400),
    },
    "history_two": {
        "tool": "get_history",
        "arguments": {"symbol": "TCS", "exchange": "NSE", "interval": "D"},
        "payload": _candles([4100.0, 4080.0, 4121.5, 4150.0], _epoch(2026, 12, 11), 86_400),
    },
    "history_crude": {
        "tool": "get_history",
        "arguments": {"symbol": "CRUDEOIL18JAN27FUT", "exchange": "MCX", "interval": "D"},
        "payload": _candles([6010.0, 6055.0, 5990.0], _epoch(2026, 12, 14), 86_400),
    },
    "bars": {
        "tool": "get_history",
        "arguments": {"symbol": "INFY", "exchange": "NSE", "interval": "15m"},
        "payload": _candles([1500.0, 1502.0, 1499.5, 1503.25], _epoch(2026, 12, 16, 10, 0), 900),
    },
    "weeks": {
        "payload": [{"date": day, "close": 100.0 + i} for i, day in enumerate(_days(5, date(2026, 11, 16), 7))],
    },
    "months": {
        "payload": [
            {"month": "2026-09", "aum": 100.0},
            {"month": "2026-10", "aum": 110.0},
            {"month": "2026-11", "aum": 115.5},
            {"month": "2026-12", "aum": 117.0},
        ]
    },
    "flows": {
        "payload": [
            {"date": day, "fii": 900.0 + 31 * i, "dii": 1200.5 - 17 * i}
            for i, day in enumerate(_days(6, date(2026, 12, 7)))
        ]
    },
    "pattern": {
        "payload": [
            {"quarter": "Mar 2026", "promoter_share": 51.0, "fii_share": 20.0, "public_share": 29.0},
            {"quarter": "Jun 2026", "promoter_share": 50.5, "fii_share": 21.5, "public_share": 28.0},
            {"quarter": "Sep 2026", "promoter_share": 50.1, "fii_share": 22.0, "public_share": 27.9},
        ]
    },
    "volumes": {"payload": [{"date": day, "volume": 1000 * i} for i, day in enumerate(_days(4, date(2026, 12, 1)), 1)]},
    "trades_a_day": {"payload": [{"date": day, "trades": 3 * i} for i, day in enumerate(_days(4, date(2026, 12, 1)), 1)]},
    "open_interest": {"payload": [{"date": day, "oi": 5000 - 7 * i} for i, day in enumerate(_days(4, date(2026, 12, 1)))]},
    "many_lines": {
        "payload": [
            {"date": day, **{f"sector_{n}": 100.0 + n * i for n in range(10)}}
            for i, day in enumerate(_days(5, date(2026, 12, 7)))
        ]
    },
    "long_series": {
        "payload": [
            {"ts": _epoch(2026, 1, 1) + 86_400 * i, "nav": 10.0 + (i * 7919 % 1000) / 100} for i in range(300)
        ]
        + [{"ts": _epoch(2026, 1, 1) + 86_400 * 300 + 3600 * i, "nav": 11.0} for i in range(150)]
    },
    "cut": {
        "tool": "get_history",
        "cut": "the read left 172 rows out",
        "payload": [{"symbol": "A", "ltp": 1.0}, {"symbol": "B", "ltp": 2.0}],
    },
    "page": {"payload": {"columns": ["sector", "pe"], "rows": [["Bank", 14.2], ["IT", "28.10"], ["Auto", 21]]}},
    "crypto": {
        "tool": "get_positions",
        "payload": [
            {"symbol": "BTCUSD.P", "exchange": "CRYPTO", "pnl": 12.5},
            {"symbol": "ETHUSD.P", "exchange": "CRYPTO", "pnl": -3.0},
        ],
    },
    "dollars": {
        "payload": [{"symbol": "AAPL", "currency": "USD", "value": 1200.0}, {"symbol": "MSFT", "currency": "USD", "value": 900.0}]
    },
    "own_move": {
        "payload": [
            {"symbol": "A", "prev_close": 100.0, "ltp": 110.0, "change_pct": 10.0},
            {"symbol": "B", "prev_close": 50.0, "ltp": 45.0, "change_pct": -10.0},
        ]
    },
    "own_source": {"payload": [{"source": "NSE", "symbol": "A", "ltp": 5.0}]},
    "no_names": {"payload": [{"ltp": 1.5}, {"ltp": 2.5}, {"ltp": 1.5}]},
    "wide": {"payload": [{"symbol": s, **{f"c{i:02d}": i + n for i in range(65)}} for n, s in enumerate("AB")]},
}

#: The reads drawn as every shape in turn.
ALONE = [name for name in READS if name not in {"long_series", "own_source"}]
#: Cases past those: reads together, options, and times within a session.
CASES: list[dict[str, Any]] = [
    {"reads": ["long_series"], "shape": "series"},
    {"reads": ["history", "history_two"], "shape": "auto"},
    {"reads": ["history", "history_two"], "shape": "series"},
    {"reads": ["history", "history_two"], "shape": "table"},
    {"reads": ["history", "history_crude"], "shape": "series"},
    {"reads": ["quote", "one_number"], "shape": "compare"},
    {"reads": ["quote", "own_source"], "shape": "table"},
    {"reads": ["one_figure", "own_source"], "shape": "ranking"},
    {"reads": ["cut", "one_figure"], "shape": "values"},
    {"reads": ["cut", "one_figure"], "shape": "ranking"},
    {"reads": ["quotes", "one_figure"], "shape": "change"},
    {"reads": ["wide", "one_figure"], "shape": "table"},
    {"reads": ["volumes", "open_interest"], "shape": "series"},
    {"reads": ["gainers"], "shape": "ranking", "options": {"value": "ltp", "limit": 2}},
    {"reads": ["gainers"], "shape": "ranking", "options": {"value": "ltp", "limit": 2, "sort": "asc"}},
    {"reads": ["gainers"], "shape": "ranking", "options": {"value": "ltp", "sort": "asc"}},
    {"reads": ["gainers"], "shape": "ranking", "options": {"value": "change_pct"}},
    {"reads": ["gainers"], "shape": "ranking", "options": {"value": "symbol"}},
    {"reads": ["gainers"], "shape": "values", "options": {"value": "ltp", "limit": 3}},
    {"reads": ["pnl"], "shape": "change", "options": {"limit": 5}},
    {"reads": ["pnl"], "shape": "ranking", "options": {"sort": "asc", "limit": 4}},
    {"reads": ["quotes"], "shape": "change", "options": {"value": "volume"}},
    {"reads": ["quotes"], "shape": "compare", "options": {"values": ["ltp", "volume"]}},
    {"reads": ["quotes"], "shape": "compare", "options": {"values": ["ltp"]}},
    {"reads": ["chain"], "shape": "ranking", "options": {"value": "pe_oi", "limit": 3}},
    {"reads": ["chain"], "shape": "range", "options": {"values": ["ce_oi", "pe_oi"]}},
    {"reads": ["chain"], "shape": "range", "options": {"values": ["ce_oi", "nothing"]}},
    {"reads": ["holders"], "shape": "composition", "options": {"value": "share_pct"}},
    {"reads": ["funds"], "shape": "headline", "options": {"value": "availablecash"}},
    {"reads": ["quote"], "shape": "meter", "options": {"value": "OPEN"}},
    {"reads": ["history"], "shape": "series", "options": {"values": ["open", "close"]}},
    {"reads": ["history"], "shape": "series", "options": {"values": ["close", "volume"]}},
    {"reads": ["history"], "shape": "series", "options": {"value": "volume"}},
    {"reads": ["history"], "shape": "series", "options": {"values": ["close", "none"]}},
    {"reads": ["flows"], "shape": "composition_over_time", "options": {"values": ["fii", "dii"]}},
    {"reads": ["wide"], "shape": "ranking", "options": {"value": "c60"}},
    *(
        {"reads": [read], "shape": shape, "now": now, "sessions": sessions}
        for read, shape, now, sessions in (
            # Mid-session on the last day, then after its close.
            ("history_crude", "series", "2026-12-16T22:30:00+05:30", ["MCX 2026-12-16 09:00 23:55"]),
            ("history_crude", "series", "2026-12-16T23:55:00+05:30", ["MCX 2026-12-16 09:00 23:55"]),
            ("history_crude", "series", "2026-12-16T08:59:59+05:30", ["MCX 2026-12-16 09:00 23:55"]),
            ("history", "series", "2026-12-14T12:00:00+05:30", ["NSE 2026-12-14 09:15 15:30"]),
            # A bar of 15 minutes from 10:45, still forming and then whole.
            ("bars", "series", "2026-12-16T10:50:00+05:30", ["NSE 2026-12-16 09:15 15:30"]),
            ("bars", "series", "2026-12-16T11:00:00+05:30", ["NSE 2026-12-16 09:15 15:30"]),
            # The week of Monday the 14th, whose Friday is shut.
            ("weeks", "auto", "2026-12-16T18:00:00+05:30", ["NSE 2026-12-14 09:15 15:30", "NSE 2026-12-17 09:15 15:30"]),
            ("weeks", "auto", "2026-12-17T15:30:00+05:30", ["NSE 2026-12-14 09:15 15:30", "NSE 2026-12-17 09:15 15:30"]),
            ("months", "auto", "2026-12-16T18:00:00+05:30", ["NSE 2026-12-01 09:15 15:30", "NSE 2026-12-31 09:15 15:30"]),
            ("months", "auto", "2026-12-01T09:00:00+05:30", ["NSE 2026-12-01 09:15 15:30", "NSE 2026-12-31 09:15 15:30"]),
            ("flows", "composition_over_time", "2026-12-12T12:00:00+05:30", ["NSE 2026-12-12 09:15 15:30"]),
            ("many_lines", "series", "2026-12-11T12:00:00+05:30", ["NSE 2026-12-11 09:15 15:30"]),
        )
    ),
]


def _card(read: str, title: str, data: dict[str, Any], mode: str = "live") -> dict[str, Any]:
    spec = {"read": read, "args": {}, "data": data, "as_of": 1765600000.0, "mode": mode}
    return {"type": "viz", "kind": "snapshot", "title": title, "source": title, "spec": spec}


def _typed(*lines: str, pages: tuple[str, ...] = ()) -> dict[str, Any]:
    frame: dict[str, Any] = {"type": "ui", "content": "\n".join(lines)}
    return {**frame, "pages": list(pages)} if pages else frame


_POSITION = {
    "symbol": "SBIN",
    "exchange": "NSE",
    "product": "MIS",
    "quantity": -10,
    "average_price": "800.00",
    "ltp": None,
    "pnl": 1234567.5,
}
_BOOK = {
    "bids": [{"price": 1520, "quantity": 5}, {"price": 1519.5, "quantity": 12}],
    "asks": [{"price": 1521, "quantity": 7}],
    "ltp": 1520.5,
    "totalbuyqty": 170000,
    "totalsellqty": 7,
}
#: Stored frames of an answer: a data tool's card, and views the model wrote.
REPORTS: dict[str, dict[str, Any]] = {
    "positions": _card("positions", "Positions", {"positions": [_POSITION]}),
    "positions in analyzer mode": _card(
        "positions", "Positions", {"positions": [_POSITION] * 17}, "analyze"
    ),
    "no positions": _card("positions", "Positions", {"positions": []}),
    "holdings": _card(
        "holdings",
        "Holdings",
        {
            "holdings": [
                {
                    "symbol": "INFY",
                    "exchange": "NSE",
                    "product": "CNC",
                    "quantity": 40,
                    "pnl": -4950.75,
                    "pnlpercent": -3.1,
                }
            ],
            "statistics": {"totalholdingvalue": 52800.0},
        },
    ),
    "orders": _card(
        "orderbook",
        "Order book",
        {
            "orders": [
                {
                    "symbol": "NIFTY30DEC26FUT",
                    "exchange": "NFO",
                    "action": "BUY",
                    "quantity": 75,
                    "price": 0,
                    "trigger_price": 0,
                    "pricetype": "MARKET",
                    "product": "NRML",
                    "order_status": "complete",
                    "orderid": "251216000000001",
                    "timestamp": "2026-12-16 09:20:11",
                }
            ],
            "statistics": {"total_buy_orders": 1, "total_sell_orders": 0},
        },
    ),
    "funds": _card(
        "funds", "Funds", {"funds": {"availablecash": "1250000.75", "utiliseddebits": "0.00"}}
    ),
    "a book": _card("depth", "Depth NATURALGAS19DEC26FUT", {"depth": _BOOK}),
    "a book without bids": _card("depth", "Depth", {"depth": {**_BOOK, "bids": []}}),
    "an empty book": _card("depth", "Depth", {"depth": {"bids": [], "asks": []}}),
    "a chart": {"type": "viz", "kind": "candles", "title": "SBIN", "spec": {"bars": [[1, 2]]}},
    "a table and a chart": _typed(
        "root = Col([Card([title, t, c])])",
        'title = Title("Sector moves", "md")',
        't = Table(["Sector", "Change %"], [["Bank", 1.25], ["IT", Badge("-0.5", "danger")]])',
        'c = Chart("bar", [{s: "Bank", v: 125000}, {s: "IT", v: -50}], "s", ["v"], '
        'null, false, 200, ["Turnover"])',
    ),
    "a table with its pages": _typed(
        'root = Col([t, WebSources(["https://www.example.com/a"])])',
        't = Table(["Company [x](y)", "P/E"], [["A | B", 24.5], ["<b>C</b>", null]])',
        pages=("https://www.example.com/a", "https://example.com/b", "https://data.example.org/c"),
    ),
    "the branch a written test picks": _typed(
        "root = Col([p, a])",
        'p = false ? Table(["P&L"], [[100]]) : Table(["P&L"], [[-100]])',
        'a = true && Table(["Q"], [[100]])',
    ),
    "a chart that names nothing": _typed(
        "root = Col([c])", 'c = Chart("pie", [{name: "Bank", value: 20}, {name: "IT", value: 80}])'
    ),
    "rows under names": _typed(
        "root = Col([t])",
        "t = Table(headers, rows)",
        'headers = ["P&L"]',
        "rows = [[100], one]",
        "one = [5]",
    ),
    "a chart along dates": _typed(
        "root = Col([c])",
        'c = Chart("line", [{date: "2026-12-14", close: 1}, {date: "2026-12-15", close: 2.5}])',
    ),
    "twenty rows": _typed(
        "root = Col([t])",
        't = Table(["N"], [' + ", ".join(f"[{at}]" for at in range(20)) + "])",
    ),
    "a branch the trader picks": _typed(
        "$show = true",
        "root = Col([p])",
        'p = $show ? Table(["P&L"], [[1]]) : Table(["P&L"], [[2]])',
    ),
    "a row that is read": _typed(
        "root = Col([t])",
        't = Table(["P&L"], [[1], q.rows])',
        'q = Query("positions", {}, {})',
    ),
    "a cell in a circle": _typed(
        "root = Col([t])", 't = Table(["P&L"], rows)', "rows = [[a]]", "a = b", "b = a"
    ),
    "rows in a circle": _typed("root = Col([t])", 't = Table(["Qty"], a)', "a = b", "b = a"),
    "a figure too large": _typed(
        "root = Col([t])", f't = Table(["Qty"], [[1{"0" * 400} / 3]])'
    ),
    "a title the trader picks": _typed(
        '$sym = "INFY"',
        "root = Col([h, t])",
        "h = Title($sym)",
        't = Table(["Symbol", "Qty"], [["INFY", 5]])',
    ),
    "a chart of a read": _typed(
        "root = Col([c])",
        'q = Query("positions", {}, {})',
        'c = Chart("bar", q.positions, "symbol", ["pnl"])',
    ),
}
#: What the view is called in the recorded texts.
TITLE = "What was read"
OWN_MOVE = (
    "The web adds its worked out move to a read that has a column of that key already, so its "
    "table shows two. The desktop's shows the read's own."
)


def _sessions(listed: list[str]) -> dict[tuple[str, str], tuple[datetime, datetime]]:
    found = {}
    for entry in listed:
        exchange, day, opens, closes = entry.split()
        found[(exchange, day)] = (
            datetime.fromisoformat(f"{day}T{opens}:00+05:30"),
            datetime.fromisoformat(f"{day}T{closes}:00+05:30"),
        )
    return found


def _named(data_table: Any, name: str, keep: list[str]) -> Any:
    read = READS[name]
    arguments, tool = read.get("arguments", {}), read.get("tool", "call_mcp_tool")
    table = data_table.read_table(read["payload"], keep=keep)
    if read.get("cut"):
        table = data_table.Table(
            table.columns, table.rows, table.dropped, read["cut"], table.hidden
        )
    return data_table.Named(
        arguments.get("symbol") or arguments.get("underlying") or name,
        table,
        data_table.currency_of(table, read["payload"], tool, arguments),
        data_table.exchange_of(table, arguments),
    )


def record(data_table: Any, data_shapes: Any, data_text: Any) -> list[dict[str, Any]]:
    """Every case with the view the web chose for it."""
    cases = [{"reads": [name], "shape": shape} for name in ALONE for shape in EVERY_SHAPE] + CASES
    out = []
    for case in cases:
        options = case.get("options", {})
        now = datetime.fromisoformat(case["now"]) if "now" in case else NOW
        sessions = _sessions(case.get("sessions", []))
        data_shapes._now = now.timestamp
        data_shapes._session_window = lambda day, exchange, held=sessions: held.get(
            (exchange, day.isoformat())
        )
        keep = [*([options["value"]] if "value" in options else []), *options.get("values", [])]
        sources = [_named(data_table, name, keep) for name in case["reads"]]
        drawn = data_shapes.choose(case["shape"], sources, options)
        plain = data_shapes.table_spec(sources)
        table = drawn.spec["table"]
        entry = {
            **case,
            "drawn": {"shape": drawn.shape, "view": drawn.view, "reason": drawn.reason},
            "chart": drawn.spec["chart"],
            # The read's own table, unless the view adds to it.
            "table": "plain" if table == plain else table,
        }
        if case["shape"] == "table":
            entry["table"] = table
        keys = [column["key"] for column in table["columns"]]
        if keys.count("change_pct") > 1:
            entry["web_defect"] = OWN_MOVE
        if entry["table"] != "plain":
            entry["text"] = data_text.as_text(drawn.spec, TITLE)
            entry["markdown"] = data_text.as_markdown(drawn.spec, TITLE)
        out.append(entry)
    return out


def told(data_text: Any) -> list[dict[str, Any]]:
    """Every stored frame with the Markdown the web puts into a report."""
    return [
        {"about": about, "frame": frame, "texts": data_text.tables_drawn([frame])}
        for about, frame in REPORTS.items()
    ]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("web", type=Path)
    parser.add_argument("--commit", required=True, help="the web commit that is read")
    asked = parser.parse_args()
    sys.path.insert(0, str(asked.web.resolve()))
    os.chdir(tempfile.mkdtemp(prefix="capture-web-views-"))
    from services.agent import data_shapes, data_table, data_text  # noqa: PLC0415 - on the path only now

    cases = record(data_table, data_shapes, data_text)
    line = lambda value: json.dumps(value, ensure_ascii=False, separators=(",", ":"))  # noqa: E731
    reads = ",\n".join(f"{line(name)}:{line(read)}" for name, read in READS.items())
    comment = (
        "Generated from the web's services/agent/data_shapes.py by "
        "scripts/agent/capture_web_views.py. Never edit by hand."
    )
    OUT.write_text(
        f'{{"_comment":{line(comment)},\n"web_commit":{line(asked.commit)},\n'
        f'"now":{line(NOW.isoformat())},\n"reads":{{\n{reads}\n}},\n"cases":[\n'
        + ",\n".join(line(case) for case in cases)
        + '\n],\n"reports":[\n'
        + ",\n".join(line(case) for case in told(data_text))
        + "\n]}\n",
        encoding="utf-8",
    )
    print(f"wrote {OUT.name}: {len(READS)} reads, {len(cases)} cases")


if __name__ == "__main__":
    main()
