"""Regenerate the market holiday seed from OpenAlgo web.

Reads the holiday lists in database/market_calendar_db.py of a web tree (its
shipped_holidays_<year> functions) and writes them to
src-tauri/src/db/sqlite/market_calendar_seed.json, which the desktop's market
calendar migrations seed from. Only those functions and the plain constants
they read are run, so neither the web's database nor its packages are needed.

Usage (from the repository root):
    python3 scripts/gen_market_calendar_seed.py ../openalgo

A year added here reaches installs that already have a calendar only through a
migration of its own (market_calendar::add_holidays_2027 is the example).
"""

import ast
import json
import os
import sys
from datetime import date, datetime, time, timedelta, timezone

PREFIX = "shipped_holidays_"


class India:
    """pytz's `localize` for India, which has one offset all year."""

    @staticmethod
    def localize(moment):
        return moment.replace(tzinfo=timezone(timedelta(hours=5, minutes=30)))


def shipped(source):
    """{year: holidays} of the web module's text."""
    kept = [
        node
        for node in ast.parse(source).body
        if (isinstance(node, ast.FunctionDef) and node.name.startswith(PREFIX))
        or (
            isinstance(node, ast.Assign)
            and all(isinstance(t, ast.Name) and "MUHURAT" in t.id for t in node.targets)
        )
    ]
    names = {"date": date, "datetime": datetime, "time": time, "IST": India}
    exec(compile(ast.Module(kept, []), "market_calendar_db.py", "exec"), names)  # noqa: S102
    return {
        name[len(PREFIX) :]: call() for name, call in sorted(names.items()) if name.startswith(PREFIX)
    }


def main():
    web_root = sys.argv[1] if len(sys.argv) > 1 else "../openalgo"
    path = os.path.join(web_root, "database", "market_calendar_db.py")
    with open(path, encoding="utf-8") as f:
        seed = shipped(f.read())
    for rows in seed.values():
        for row in rows:
            row.setdefault("holiday_type", "TRADING_HOLIDAY")
    target = os.path.join("src-tauri", "src", "db", "sqlite", "market_calendar_seed.json")
    with open(target, "w", encoding="utf-8") as f:
        json.dump(seed, f, indent=1)
        f.write("\n")
    print(target, {y: len(r) for y, r in seed.items()})


if __name__ == "__main__":
    main()
