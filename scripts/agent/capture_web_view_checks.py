"""Answer a set of views with the web's own check of them.

`src-tauri/tests/fixtures/agent/openui_checks.json` holds programs a model
could send `render_ui`: the ones the web's tests check, the examples of its
guides, the inputs of the OpenUI Lang specification, and hostile ones (script,
addresses, pages to open, deep and repeated nesting). With each is the web's
answer: the pages it may cite and the names that are not shown, or the words
the model is refused with. `agent::openui` must give the same answer.

Usage, from the desktop repository root, with the web's own environment and an
export of the web commit (`git archive <sha>`):

    /path/to/openalgo/.venv/bin/python -I -B scripts/agent/capture_web_view_checks.py /path/to/export --commit <sha>

The programs stay what the file holds; only the answers are written again. To
add a program, append `{"markup": ..., "noted": [...]}` to `cases` and run it.
`noted` are the pages the turn's web steps returned or opened.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

FIXTURE = Path(__file__).resolve().parents[2] / "src-tauri/tests/fixtures/agent/openui_checks.json"
REFUSAL = "The 'markup' argument is invalid: "


def answers(web_root: Path, cases: list[dict]) -> list[dict]:
    """Each case with what the web says of it."""
    sys.path[:0] = [str(web_root), str(web_root / "test")]
    # The web's own test defaults: no .env is read and no real database opened.
    import conftest  # noqa: F401, PLC0415
    from agno.exceptions import RetryAgentRun  # noqa: PLC0415

    from services.agent import web_sources  # noqa: PLC0415
    from services.agent.tools import openui  # noqa: PLC0415

    answered = []
    for case in cases:
        markup, noted = case["markup"], case["noted"]
        log = web_sources.WebPageLog()
        log.note(noted)
        said: dict = {"markup": markup, "noted": noted}
        try:
            program = openui.check_markup(markup, log)
        except RetryAgentRun as refused:
            said["refused"] = str(refused).removeprefix(REFUSAL)
        else:
            said["pages"] = openui.cited_pages(program)
            said["orphans"] = list(program.orphans)
        answered.append(said)
    return answered


def write(commit: str, cases: list[dict]) -> None:
    lines = ",\n".join("    " + json.dumps(case, ensure_ascii=True) for case in cases)
    comment = (
        "Views and the web's answer to each, by scripts/agent/capture_web_view_checks.py. "
        "Add programs by hand, never an answer."
    )
    FIXTURE.write_text(
        f'{{\n  "_comment": {json.dumps(comment)},\n  "web_commit": {json.dumps(commit)},\n'
        f'  "cases": [\n{lines}\n  ]\n}}\n',
        encoding="utf-8",
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("web_root", type=Path)
    parser.add_argument("--commit", required=True)
    options = parser.parse_args()
    held = json.loads(FIXTURE.read_text(encoding="utf-8"))["cases"]
    write(options.commit, answers(options.web_root.resolve(), held))
    print(f"wrote {FIXTURE}: {len(held)} views")
