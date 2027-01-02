"""Record what the web's tool directory tells the model as the desktop's contract fixture.

The web sends an API chat its core tools whole and the rest as one line each
behind `describe_tools` and `call_tool` (`services/agent/tool_directory.py`).
This runs that module over the tools the desktop ships (`specs.json` and
`specs_ahead.json`) and writes `src-tauri/tests/fixtures/agent/tool_directory.json`:
the names sent whole, the two tools as the model reads them, the line of every
tool, and the answers to a lookup, an unknown name and a call made before the
schema was read. `agent::tools::directory`'s tests pin the desktop to it.

The web is never modified; the environment and the stand-ins are those of
`capture_web_tools.py`, which this imports.

    /path/to/scratch/venv/bin/python -I -B scripts/agent/capture_tool_directory.py \
        /path/to/openalgo --commit <sha>

Regenerate only from the web; never edit the fixture by hand.
"""

from __future__ import annotations

import sys

sys.dont_write_bytecode = True
sys.path.insert(0, str(__import__("pathlib").Path(__file__).resolve().parent))

import argparse  # noqa: E402 - after the bytecode switch
import importlib  # noqa: E402
import json  # noqa: E402
from pathlib import Path  # noqa: E402

from capture_web_tools import AHEAD, REPO, _registry, _write  # noqa: E402

SPECS = REPO / "src-tauri/src/agent/tools/specs.json"
FIXTURE = REPO / "src-tauri/tests/fixtures/agent/tool_directory.json"
#: The tool the recorded answers are about, and one there is not.
ASKED, UNKNOWN = "get_depth", "buy_everything"


def _functions() -> dict:
    """The desktop's tools as agno functions, as the model is sent them."""
    from agno.tools.function import Function

    specs = {
        name: entry
        for path in (SPECS, AHEAD)
        for name, entry in json.loads(path.read_text(encoding="utf-8"))["tools"].items()
    }
    return {
        name: Function(
            name=name, description=entry["description"], parameters=entry["parameters"]
        )
        for name, entry in specs.items()
    }


def main(web_root: str, commit: str) -> None:
    _registry(Path(web_root).resolve())
    web = importlib.import_module("services.agent.tool_directory")
    bridge = importlib.import_module("services.agent.engines.bridge_tools")
    functions = _functions()
    behind = {name: functions[name] for name in (ASKED, "get_option_chain")}
    directory = web.Directory(behind)
    again = f"Call call_tool again now, with name {ASKED}"
    _write(
        FIXTURE,
        {
            "_comment": (
                "Captured from the web's services/agent/tool_directory.py by "
                "scripts/agent/capture_tool_directory.py. Regenerate only from the web."
            ),
            "web_commit": commit,
            "sent_whole": sorted(bridge.CORE_TOOLS | web.NAMED_BY_PROMPT),
            "behind": list(behind),
            "describe_tools": {
                "description": directory.describe_description(),
                "parameters": dict(web.DESCRIBE_SCHEMA),
            },
            "call_tool": {
                "description": web.CALL_DESCRIPTION,
                "parameters": dict(web.CALL_SCHEMA),
            },
            "lines": {name: web._summary(function) for name, function in functions.items()},
            "described": directory.describe([ASKED, UNKNOWN]).text,
            "described_unknown": directory.describe([UNKNOWN]).text,
            "called_unknown": directory.call(UNKNOWN, {}).text,
            "details": bridge.details_answer(functions[ASKED], "The refusal.", again),
            "through": web.THROUGH.format(name=ASKED),
        },
    )
    print(f"wrote {FIXTURE}: {len(functions)} tools")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Record the web's tool directory.")
    parser.add_argument("web_root", help="the OpenAlgo web checkout, or an export of one commit")
    parser.add_argument("--commit", required=True, help="the web commit that was read")
    options = parser.parse_args()
    main(options.web_root, options.commit)
