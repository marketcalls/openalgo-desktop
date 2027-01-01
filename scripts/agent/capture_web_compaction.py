"""Record how the web agent summarises a long chat as the desktop's contract fixture.

Reads the web's `services/agent/compaction.py` and writes
`src-tauri/tests/fixtures/agent/compaction.json`: its limits, the instructions
and the request the model that writes the summary reads, the system prompt's
section a summary is carried in, and when a summary is due. The desktop's tests
(`agent::long_chats`) must reproduce them byte for byte.

A call's arguments are written as Python text on the web (`{'symbol': 'SBIN'}`)
and as JSON on the desktop, so the samples name them as plain text.

Usage, from the desktop repository root; the web's database, threads and logging
are replaced by inert stand-ins, so plain Python loads it and nothing is read or
written but the fixture:

    python3 -I -B scripts/agent/capture_web_compaction.py /path/to/openalgo

Regenerate only from the web; never edit the fixture by hand.
"""

from __future__ import annotations

import json
import logging
import sys
import types
from pathlib import Path

FIXTURE = (
    Path(__file__).resolve().parents[2] / "src-tauri/tests/fixtures/agent/compaction.json"
)


class _Rows:
    """The stand-in for the web's `agent_db`: one chat's rows, held in memory."""

    def __init__(self) -> None:
        self.rows: list[dict] = []

    def latest_compaction(self, _chat: int) -> dict | None:
        folds = [row for row in self.rows if row["role"] == "compaction"]
        return folds[-1] if folds else None

    def turn_rows(self, _chat: int, *, from_id: int = 0, with_text: bool = False) -> list[dict]:
        return [row for row in self.rows if row["id"] >= from_id]


def _module(name: str, **members: object) -> None:
    module = types.ModuleType(name)
    module.__path__ = []
    for key, value in members.items():
        setattr(module, key, value)
    sys.modules[name] = module


def _web(web_root: str):
    sys.path.insert(0, web_root)
    store = _Rows()
    _module("database", agent_db=store)
    _module("utils", real_threading=types.SimpleNamespace(Lock=lambda: None))
    _module("utils.db_sessions", remove_all_scoped_sessions=lambda: None)
    _module("utils.logging", get_logger=logging.getLogger)
    import services.agent  # noqa: PLC0415 - on the path only now

    ledger = types.SimpleNamespace(COMPACTION="compaction", Follow=None, FOLLOW=None, Tokens=None)
    services.agent.usage_ledger = ledger
    sys.modules["services.agent.usage_ledger"] = ledger
    from services.agent import compaction  # noqa: PLC0415

    return compaction, store


def _exchange(first: int, index: int, usage: dict | None = None, confirm: bool = False) -> list:
    notices = [{"type": "confirm", "run_id": f"run-{index}"}] if confirm else []
    if usage is not None:
        notices.append({"type": "usage", **usage})
    notices.append({"type": "run", "run_id": f"run-{index}"})
    tools = [{"id": f"t{index}", "name": "get_quote", "args": "NIFTY", "ok": True}]
    return [
        {"id": first, "role": "user", "content": f"question {index}", "notices": [], "tools": []},
        {
            "id": first + 1,
            "role": "assistant",
            "content": f"answer {index}",
            "notices": notices,
            "tools": tools,
        },
    ]


def _chat(turns: int, usage: dict | None = None) -> list[dict]:
    rows: list[dict] = []
    for index in range(turns):
        last = usage if index == turns - 1 else None
        rows += _exchange(len(rows) + 1, index, last)
    return rows


def _folded(rows: list[dict], kept: int, summary: str, by: str = "auto") -> list[dict]:
    meta = {"type": "compaction", "by": by}
    if by != "fresh":
        meta |= {"first_kept_message_id": kept, "folded_messages": kept - 1}
    row = {"id": len(rows) + 1, "role": "compaction", "content": summary, "notices": [meta]}
    return [*rows, {**row, "tools": []}]


def _due(compaction, store: _Rows) -> list[dict]:
    full = {"context_tokens": 102_400, "context_window": 128_000}
    one_run = _exchange(1, 0, confirm=True)
    resumed = {**one_run[1], "id": 3, "notices": [{"type": "run", "run_id": "run-0"}]}
    chats = {
        "shorter than the window": _chat(7),
        "a full window": _chat(8),
        "near the context window": _chat(3, full),
        "just under it": _chat(3, {**full, "context_tokens": 102_399}),
        "a model the catalog does not know": _chat(
            3, {"context_tokens": 102_400, "context_window": None}
        ),
        "nothing older than what is kept": _chat(2, full),
        "a run that went on after an approval counts once": [
            *one_run,
            resumed,
            *[
                {**row, "id": row["id"] + 3}
                for index in range(1, 7)
                for row in _exchange(2 * index - 1, index)
            ],
        ],
        "counted from the last summary": _folded(_chat(8), 9, "Older."),
        "counted from a fresh start": _folded(_chat(8), 0, "", by="fresh"),
    }
    cases = []
    for name, rows in chats.items():
        store.rows = rows
        cases.append({"name": name, "rows": rows, "keep": compaction.due(1)})
    return cases


def _transcripts(compaction) -> list[dict]:
    chats = {
        "questions, answers and their tools": _chat(2),
        "outcomes of a tool": [
            {
                "role": "assistant",
                "content": "  done  ",
                "tools": [
                    {"name": "place_order", "ok": False, "result": "Refused."},
                    {"name": "get_quote"},
                    {"args": "", "ok": True, "result": ""},
                    {"name": "get_funds", "args": "z" * 300, "ok": True, "result": "x" * 700},
                ],
            }
        ],
        "a long message": [{"role": "user", "content": "y" * 4_100}],
        "other scripts": [{"role": "user", "content": "निफ्टी ₹ " * 600}],
    }
    return [
        {"name": name, "rows": rows, "text": compaction.transcript(rows)}
        for name, rows in chats.items()
    ]


def _past_the_cap(compaction) -> dict:
    """More turns than fit, described instead of written out."""
    made = {"turns": 40, "starts": "turn {} ", "filler": "z", "filler_chars": 3_000}
    rows = [
        {"role": "user", "content": f"turn {index} " + "z" * 3_000} for index in range(made["turns"])
    ]
    text = compaction.transcript(rows)
    return {**made, "chars": len(text), "text_starts": text[:100]}


def _prompts(compaction) -> list[dict]:
    work = {"conversation_id": 1, "first_kept": 9, "folded": 8, "source": "Operator: hello"}
    return [
        {"previous": previous, "text": compaction._prompt(compaction._Work(previous=previous, **work))}
        for previous in (None, "", "  The operator watches NIFTY.\n")
    ]


def _sections(compaction) -> list[dict]:
    built = []
    for summary in ("The operator watches NIFTY.\n- asked for one lot", "  x  ", "s" * 7_000):
        section = compaction.summary_section(summary)
        built.append(
            {
                "summary": summary,
                "key": section.key,
                "title": section.title,
                "body": section.body,
                "pinned": section.pinned,
                "order": section.order,
            }
        )
    return built


LIMITS = (
    "HISTORY_RUNS",
    "KEEP_ON_WINDOW",
    "KEEP_ON_PRESSURE",
    "KEEP_BY_HAND",
    "CONTEXT_FRACTION",
    "FALLBACK_WINDOW",
    "SUMMARY_TIMEOUT_S",
    "FOLD_WAIT_S",
    "MAX_SOURCE_CHARS",
    "MAX_MESSAGE_CHARS",
    "MAX_TOOL_CHARS",
    "MAX_TOOL_RESULT_CHARS",
    "MAX_SUMMARY_CHARS",
)


def main(web_root: str) -> None:
    compaction, store = _web(web_root)
    fixture = {
        "_comment": (
            "Captured from the web's services/agent/compaction.py by "
            "scripts/agent/capture_web_compaction.py. Regenerate only from the web."
        ),
        "limits": {name: getattr(compaction, name) for name in LIMITS},
        "instructions": compaction.SUMMARY_INSTRUCTIONS,
        "sections": _sections(compaction),
        "prompts": _prompts(compaction),
        "transcripts": _transcripts(compaction),
        "past_the_cap": _past_the_cap(compaction),
        "due": _due(compaction, store),
    }
    text = json.dumps(fixture, indent=2, ensure_ascii=False)
    FIXTURE.write_text(text + "\n", encoding="utf-8")
    print(f"wrote {FIXTURE}")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("usage: capture_web_compaction.py /path/to/openalgo")
    main(sys.argv[1])
