"""Record every web agent tool's spec as the desktop's contract fixture.

Builds each toolkit in the web's registry (`services/agent/tools/__init__.py`,
`TOOLKITS`) with agno, exactly as a web run does, and writes
`src-tauri/tests/fixtures/agent/tools.json`: per toolkit its key, agno name,
surfaces, required capabilities, order and description; per tool its name, the
description and JSON-schema arguments agno sends the model (`Function.to_dict`
after `process_entrypoint(strict=False)`), the surfaces it is offered on, its
toolkit and whether it needs the trader's approval; and the tool list each
surface sees, in the order the model sees it. It also writes
`src-tauri/src/agent/tools/specs.json`, the same specs for the toolkits this
version builds, which the desktop's tools are built from
(`agent::tools::specs`). Each desktop toolkit pins its
specs against this file (`agent::tools::spec_contract`), so a wording or
argument drift fails a test instead of reaching the model.

The web is never modified. Running it needs agno and its pinned dependencies,
which a scratch virtual environment outside the web repository provides (the
versions come from the web's `uv.lock`); every import of the web's database,
broker and service layer is replaced by an inert stand-in before it can run,
so nothing connects, reads `.env`, or writes a file. Bytecode is not written.

Usage, from the desktop repository root (the scratch venv holds agno==3.0.5,
pandas, numpy, pytz and their pinned dependencies):

    /path/to/scratch/venv/bin/python -I -B scripts/agent/capture_web_tools.py /path/to/openalgo

Regenerate only from the web; never edit the fixture by hand. A web change to a
description that the desktop ships before the next capture is a hunk in
`src-tauri/src/agent/tools/carried.json`, which this script never writes; after
a capture, remove each hunk the capture already has (the
`agent::tools::specs` tests name them).

A tool whose arguments changed on the web too, or that is new there, cannot be a
hunk. `--ahead` records it from a later web commit on its own, and the desktop
reads it in place of the older capture's entry:

    ... capture_web_tools.py /path/to/openalgo --ahead get_quote get_funds

It writes only `src-tauri/src/agent/tools/specs_ahead.json`, for the tools named
and the ones the file already holds, with the toolkit entry of a toolkit the
full capture does not have. A full capture deletes the file's tools,
since it has them all. The commit is read from git, or given with
`--commit <sha>` for a `git archive` export of it.
"""

from __future__ import annotations

import sys

sys.dont_write_bytecode = True

import argparse  # noqa: E402 - after the bytecode switch
import dataclasses  # noqa: E402
import importlib  # noqa: E402
import importlib.abc  # noqa: E402
import importlib.machinery  # noqa: E402
import importlib.metadata  # noqa: E402
import json  # noqa: E402
import logging  # noqa: E402
import queue  # noqa: E402
import subprocess  # noqa: E402
import threading  # noqa: E402
import time  # noqa: E402
import types  # noqa: E402
from pathlib import Path  # noqa: E402

REPO = Path(__file__).resolve().parents[2]
#: The full capture the desktop's specs are pinned against.
FIXTURE = REPO / "src-tauri/tests/fixtures/agent/tools.json"
#: The tools carried from a later web commit than the full capture.
AHEAD = REPO / "src-tauri/src/agent/tools/specs_ahead.json"
#: The place of the guide tool: after every toolkit of a run.
LAST = 1000

#: Top-level web packages whose import would touch a database, a broker, the
#: network or the filesystem. Each is replaced by an inert stand-in.
_STUBBED_TOP = frozenset(
    {
        "database",
        "extensions",
        "blueprints",
        "broker",
        "events",
        "sandbox",
        "restx_api",
        "websocket_proxy",
        "strategies",
        "upgrade",
        "app",
        "csp",
        "cors",
        "limiter",
    }
)

#: Web modules under `utils` that are pure data and load as they are.
_REAL_UTILS = frozenset({"utils", "utils.constants"})


class _Stub:
    """Anything: callable, indexable, iterable (empty), usable as a base."""

    def __init__(self, name: str) -> None:
        self._name = name

    def __getattr__(self, item: str) -> _Stub:
        if item.startswith("__") and item.endswith("__"):
            raise AttributeError(item)
        return _Stub(f"{self._name}.{item}")

    def __call__(self, *args: object, **kwargs: object) -> _Stub:
        return _Stub(f"{self._name}()")

    def __getitem__(self, item: object) -> _Stub:
        return _Stub(f"{self._name}[]")

    def __iter__(self):
        return iter(())

    def __or__(self, other: object) -> _Stub:
        return self

    __ror__ = __or__

    def __mro_entries__(self, bases: tuple) -> tuple:
        return (object,)

    def __repr__(self) -> str:
        return f"<stub {self._name}>"


class _StubModule(types.ModuleType):
    def __getattr__(self, item: str) -> object:
        if item.startswith("__") and item.endswith("__"):
            raise AttributeError(item)
        return _Stub(f"{self.__name__}.{item}")


class _StubLoader(importlib.abc.Loader):
    def create_module(self, spec: importlib.machinery.ModuleSpec) -> types.ModuleType:
        module = _StubModule(spec.name)
        module.__path__ = []  # a package, so submodules resolve to stubs too
        return module

    def exec_module(self, module: types.ModuleType) -> None:
        return None


class _ShimLoader(importlib.abc.Loader):
    """Small real stand-ins for web utilities with import-time side effects."""

    def create_module(self, spec: importlib.machinery.ModuleSpec) -> types.ModuleType | None:
        return None

    def exec_module(self, module: types.ModuleType) -> None:
        if module.__name__ == "utils.logging":
            module.get_logger = logging.getLogger
            module.redact_text = lambda text: text
        elif module.__name__ == "utils.real_threading":
            module.run_on_hub = lambda fn, *a, timeout=None, **k: fn(*a, **k)
            module.HubQueueFull = type("HubQueueFull", (RuntimeError,), {})
            module.is_eventlet_active = lambda: False
            module.on_hub_thread = lambda: False
            module.wait_for = lambda waited, timeout=None: waited.wait(timeout)
            for name in ("Lock", "RLock", "Event", "Thread", "Condition", "get_ident"):
                setattr(module, name, getattr(threading, name))
            module.Queue, module.Empty, module.Full = queue.Queue, queue.Empty, queue.Full
            module.sleep = time.sleep
            module.join = lambda thread, timeout=None: thread.join(timeout)


_SHIMS = frozenset({"utils.logging", "utils.real_threading"})

#: Third-party packages the web imports that the tool specs do not need.
_MISSING_THIRD_PARTY = frozenset(
    {
        "werkzeug",
        "flask",
        "flask_socketio",
        "sqlalchemy",
        "litellm",
        "cachetools",
        "eventlet",
        "duckdb",
        "jwt",
        "psutil",
    }
)


class _WebIsolation(importlib.abc.MetaPathFinder):
    """Let the agent package load for real; stand in for everything heavy."""

    def find_spec(self, fullname, path, target=None):
        if fullname in _SHIMS:
            return importlib.machinery.ModuleSpec(fullname, _ShimLoader())
        top = fullname.split(".")[0]
        if fullname in ("services", "services.agent") or fullname.startswith("services.agent."):
            return None
        if fullname in _REAL_UTILS:
            return None
        if top in _STUBBED_TOP or top in ("services", "utils"):
            return importlib.machinery.ModuleSpec(fullname, _StubLoader(), is_package=True)
        # Third-party packages the scratch environment does not carry.
        if top in _MISSING_THIRD_PARTY:
            return importlib.machinery.ModuleSpec(fullname, _StubLoader(), is_package=True)
        return None


#: Toolkits the desktop does not build (maintainer, 2026-10-27): Python
#: strategy generation. Flow (`flow_gen`) came with 1.0.5.
_NOT_IN_THIS_VERSION = frozenset({"strategy_gen"})


def _surface_names(spec, registry) -> list[str]:
    return [s for s in (registry.SURFACE_CHAT, registry.SURFACE_CHART, registry.SURFACE_VOICE) if s in spec.surfaces]


def _with_a_connector_that_asks(toolkit: type) -> None:
    """Let the connector toolkit build the tool it offers only for a connector
    some of whose tools ask first. The stand-in connector is not named in the
    descriptions: the capture keeps each tool's own words."""
    module = importlib.import_module(toolkit.__module__)
    asking = types.SimpleNamespace(spec=None, asks_approval=True)
    module.connectors_for_surface = lambda *_args, **_kwargs: (asking,)
    toolkit._describe_servers = lambda _self: None


def _context(registry, surface: str):
    return registry.ToolContext(
        api_key="capture-only",
        conversation_id=1,
        surface=surface,
        run_id="capture",
        session_id="capture",
        user_id="capture",
        trading_enabled=True,
        web_search_enabled=True,
        mcp_enabled=True,
    )


def _toolkit_tools(registry, spec) -> list[dict]:
    cls = spec.resolve()
    if spec.key == "mcp":
        _with_a_connector_that_asks(cls)
    toolkit = cls(_context(registry, _surface_names(spec, registry)[0]))
    return _tools_of(registry, spec, toolkit)


def _tools_of(registry, spec, toolkit) -> list[dict]:
    functions = toolkit.get_functions()
    tools = []
    for name, function in functions.items():
        function.process_entrypoint(strict=False)
        exposed = function.to_dict()
        tools.append(
            {
                "name": exposed["name"],
                "toolkit": spec.key,
                "agno_toolkit": toolkit.name,
                "description": exposed.get("description", ""),
                "parameters": exposed["parameters"],
                "needs_approval": bool(exposed.get("requires_confirmation", False)),
                "surfaces": _surface_names(spec, registry),
                "requires": sorted(spec.requires),
            }
        )
        if name != exposed["name"]:
            raise SystemExit(f"{spec.key}: function {name} is exposed as {exposed['name']}")
    return tools


def _registry(root: Path):
    sys.meta_path.insert(0, _WebIsolation())
    sys.path.insert(0, str(root))
    logging.disable(logging.CRITICAL)
    return importlib.import_module("services.agent.tools")


def _commit(root: Path) -> str:
    try:
        return subprocess.run(
            ["git", "-C", str(root), "rev-parse", "--short=8", "HEAD"],
            capture_output=True,
            text=True,
            check=True,
        ).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return "unknown"


def _toolkit_entry(registry, spec, built: list[dict]) -> dict:
    return {
        "key": spec.key,
        "class": spec.attr,
        "module": spec.module,
        "order": spec.order,
        "surfaces": _surface_names(spec, registry),
        "requires": sorted(spec.requires),
        "description": spec.description,
        "tools": [t["name"] for t in built],
    }


def _shipped(tool: dict) -> dict:
    """What the desktop builds a tool from (agent::tools::specs)."""
    return {key: tool[key] for key in ("description", "parameters", "needs_approval")}


def _write(path: Path, content: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(content, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def _ahead(tools: list[dict], toolkits: list[dict], commit: str) -> dict:
    return {
        "_comment": (
            "Generated from the web by scripts/agent/capture_web_tools.py --ahead: tools the "
            "desktop carries from a later web commit than specs.json. Never edit by hand."
        ),
        "web_commit": commit,
        "tools": {t["name"]: _shipped(t) for t in tools},
        "toolkits": toolkits,
    }


def _guide(registry) -> tuple[dict, list[dict]]:
    """The guide tool a run is given after every toolkit, beside `render_ui`.

    It is in no registry entry (`bridge_tools.guide_toolkit`), so its entry
    here is written with the surfaces of the toolkit it stands beside.
    """
    from services.agent.engines.bridge_tools import guide_toolkit  # noqa: PLC0415

    beside = next(spec for spec in registry.TOOLKITS if spec.key == "openui")
    context = _context(registry, _surface_names(beside, registry)[0])
    guide = guide_toolkit(context, [beside.resolve()(context)])
    spec = dataclasses.replace(
        beside, key="ui_guide", order=LAST, description="", module=guide_toolkit.__module__, attr="guide_toolkit"
    )
    built = _tools_of(registry, spec, guide)
    return _toolkit_entry(registry, spec, built), built


def capture_ahead(web_root: str, names: list[str], commit: str | None) -> None:
    """Record the named tools, and those already recorded ahead, from this commit."""
    registry = _registry(Path(web_root).resolve())
    held = json.loads(AHEAD.read_text(encoding="utf-8"))["tools"] if AHEAD.exists() else {}
    wanted = {*names, *held}
    known = {t["key"]: t for t in json.loads(FIXTURE.read_text(encoding="utf-8"))["toolkits"]}
    tools, toolkits, skipped = [], [], []
    for spec in sorted(registry.TOOLKITS, key=lambda s: (s.order, s.key)):
        try:
            built = _toolkit_tools(registry, spec)
        except ImportError as failure:  # a toolkit that needs more than the stand-ins
            skipped.append(f"{spec.key} ({failure})")
            continue
        mine = [t for t in built if t["name"] in wanted]
        tools.extend(mine)
        entry = _toolkit_entry(registry, spec, built)
        # A toolkit recorded whole stands in place of the older entry.
        if mine and (spec.key not in known or (mine == built and entry != known[spec.key])):
            toolkits.append(entry)
    entry, built = _guide(registry)
    if built[0]["name"] in wanted:
        tools.extend(built)
        toolkits.append(entry)
    missing = wanted - {t["name"] for t in tools}
    if missing:
        raise SystemExit(
            f"no tool named {', '.join(sorted(missing))}; toolkits not loaded: {skipped or 'none'}"
        )
    _write(AHEAD, _ahead(tools, toolkits, commit or _commit(Path(web_root).resolve())))
    print(f"wrote {AHEAD}: {len(tools)} tools")


def main(web_root: str) -> None:
    root = Path(web_root).resolve()
    registry = _registry(root)
    agno_version = importlib.metadata.version("agno")

    toolkits = []
    tools = []
    for spec in sorted(registry.TOOLKITS, key=lambda s: (s.order, s.key)):
        built = _toolkit_tools(registry, spec)
        toolkits.append(_toolkit_entry(registry, spec, built))
        tools.extend(built)

    by_surface = {
        surface: [t["name"] for t in tools if surface in t["surfaces"]]
        for surface in (registry.SURFACE_CHAT, registry.SURFACE_CHART, registry.SURFACE_VOICE)
    }
    commit = _commit(root)

    fixture = {
        "_comment": (
            "Captured from the web's services/agent/tools by scripts/agent/capture_web_tools.py "
            "with agno building each toolkit as a web run does. Regenerate only from the web; "
            "the desktop's tool specs must match this file."
        ),
        "web_commit": commit,
        "agno_version": agno_version,
        "capabilities": sorted(registry.CAPABILITIES),
        "toolkits": toolkits,
        "tools": tools,
        "surfaces": by_surface,
        "approval": [t["name"] for t in tools if t["needs_approval"]],
    }
    _write(FIXTURE, fixture)

    # The specs the desktop builds its tools from (agent::tools::specs): every
    # tool of a toolkit in this version, as the model is sent it.
    shipped = {
        "_comment": (
            "Generated from the web by scripts/agent/capture_web_tools.py: what the model is "
            "sent for each Agent tool. Never edit by hand."
        ),
        "web_commit": commit,
        "tools": {
            t["name"]: _shipped(t)
            for t in tools
            if t["toolkit"] not in _NOT_IN_THIS_VERSION
        },
    }
    _write(REPO / "src-tauri/src/agent/tools/specs.json", shipped)
    _write(AHEAD, _ahead([], [], commit))
    print(
        f"wrote {FIXTURE}: {len(toolkits)} toolkits, {len(tools)} tools, "
        f"chat {len(by_surface['chat'])}, chart {len(by_surface['chart'])}, "
        f"voice {len(by_surface['voice'])}, approval {len(fixture['approval'])}"
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Record the web agent's tool specs.")
    parser.add_argument("web_root", help="the OpenAlgo web checkout, or an export of one commit")
    parser.add_argument("--ahead", nargs="+", metavar="TOOL", help="record only these tools")
    parser.add_argument("--commit", help="the exported commit, when web_root is not a checkout")
    options = parser.parse_args()
    if options.ahead:
        capture_ahead(options.web_root, options.ahead, options.commit)
    else:
        main(options.web_root)
