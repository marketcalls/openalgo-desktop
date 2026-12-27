"""Record what OpenAlgo web's market calendar answers, day by day.

Runs the calendar of a web tree on a database of its own in a temporary
folder and writes the days that are neither an ordinary weekday nor an
ordinary weekend to src-tauri/tests/fixtures/market_calendar/web_answers.json,
which services::market_calendar_service::web_answers_tests holds the desktop
to. The web tree is only read; it may be a `git archive` of one commit.

Usage (from the repository root):
    uv run --no-project --with sqlalchemy --with pytz --with cachetools \\
        python scripts/record_market_calendar_answers.py <web tree> <commit>
"""

import json
import logging
import os
import sys
import tempfile
import types
from datetime import date, datetime, timedelta
from zoneinfo import ZoneInfo

YEARS = (2025, 2027)
TARGET = os.path.join(
    "src-tauri", "tests", "fixtures", "market_calendar", "web_answers.json"
)


def load(root, database):
    """The web's calendar modules, without its app, its logs or its .env."""
    sys.path.insert(0, root)
    os.environ["DATABASE_URL"] = f"sqlite:///{database}"
    quiet = types.ModuleType("utils.logging")
    quiet.get_logger = logging.getLogger
    sys.modules["utils.logging"] = quiet
    for package in ("database", "services"):
        module = types.ModuleType(package)
        module.__path__ = [os.path.join(root, package)]
        sys.modules[package] = module
    import database.market_calendar_db as calendar
    from utils import trading_calendar

    calendar.ensure_market_calendar_tables_exists()
    return calendar, trading_calendar


def clock(start_ms, end_ms):
    india = ZoneInfo("Asia/Kolkata")
    return [
        datetime.fromtimestamp(ms / 1000, india).strftime("%H:%M")
        for ms in (start_ms, end_ms)
    ]


def answers(calendar, trading_calendar, day):
    """Every answer about `day`, hours as IST `HH:MM`."""
    exchanges = calendar.SUPPORTED_EXCHANGES
    windows = {e: calendar.get_effective_session_window(day, e) for e in exchanges}
    return {
        "timings": {
            t["exchange"]: clock(t["start_time"], t["end_time"])
            for t in calendar.get_market_timings_for_date(day)
        },
        "windows": {e: clock(w["start_ms"], w["end_ms"]) for e, w in windows.items() if w},
        "holiday_for": [e for e in exchanges if calendar.is_market_holiday(day, e)],
        "holiday": calendar.is_market_holiday(day),
        "flow_trading_day": trading_calendar.is_trading_day(day),
    }


def main():
    root, commit = os.path.abspath(sys.argv[1]), sys.argv[2]
    with tempfile.TemporaryDirectory() as folder:
        calendar, trading = load(root, os.path.join(folder, "calendar.db"))
        # A Tuesday and a Saturday without a holiday.
        weekday = answers(calendar, trading, date(2026, 12, 15))
        weekend = answers(calendar, trading, date(2026, 12, 19))
        days, day = {}, date(YEARS[0], 1, 1)
        while day.year <= YEARS[1]:
            found = answers(calendar, trading, day)
            if found != (weekend if day.weekday() >= 5 else weekday):
                days[day.isoformat()] = found
            day += timedelta(days=1)
    record = {
        "source": f"OpenAlgo web {commit}, scripts/record_market_calendar_answers.py",
        "years": list(YEARS),
        "weekday": weekday,
        "weekend": weekend,
        "days": days,
    }
    os.makedirs(os.path.dirname(TARGET), exist_ok=True)
    with open(TARGET, "w", encoding="utf-8") as f:
        json.dump(record, f, indent=1)
        f.write("\n")
    print(TARGET, len(days), "days that are not ordinary")


if __name__ == "__main__":
    main()
