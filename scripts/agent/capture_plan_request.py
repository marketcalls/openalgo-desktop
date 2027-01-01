"""Record what a web plan turn sends to OpenAI's Responses API.

A `chatgpt/<name>` model on the web runs on the trader's ChatGPT plan: agno
calls `litellm.completion(...)` with the run's messages and tools, LiteLLM's
Responses bridge turns that into `POST /v1/responses`, and the web's own
`services/agent/chatgpt_plan.py` holds the body to OpenAI's rules for plan
usage (`enforce`) just before it leaves. The desktop sends the same body, and
this script pins it.

The request goes to a local fake server on an ephemeral port that records it
and answers with a minimal stream; nothing leaves the machine. No sign-in is
read or made: the web's `access_token` is replaced with a fixed placeholder.
The model cost map is the wheel's own copy (no fetch at import).

Two turns are recorded, each called as agno calls LiteLLM
(`agno.models.litellm.LiteLLM.invoke_stream`, with the web's plan model, which
sends no temperature and no top_p):

- `first`: the system prompt, the trader's message and one tool;
- `after_tool`: the same, then the model's tool call and its result.

What is written (`src-tauri/tests/fixtures/agent/plan_request.json`): per turn
the method, the path, the headers (names lower-cased, the bearer token a
placeholder) and the JSON body as sent.

Usage, from the desktop repository root, with an interpreter that holds the
web's pinned `litellm` and `agno`, and the web's source tree (read only; an
export of the commit being carried is enough):

    /path/to/python -B scripts/agent/capture_plan_request.py /path/to/openalgo

Regenerate only from the web; never edit the fixture by hand.
"""

from __future__ import annotations

import json
import os
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

OUT = Path("src-tauri/tests/fixtures/agent/plan_request.json")

TOKEN = "<access_token>"
SYSTEM_PROMPT = "You are the OpenAlgo agent. Answer from the platform's own tools."
USER_MESSAGE = "What is the last price of INFY on NSE?"
TOOL = {
    "type": "function",
    "function": {
        "name": "get_quote",
        "description": "Get the latest quote for one instrument.",
        "parameters": {
            "type": "object",
            "properties": {
                "symbol": {"type": "string", "description": "The symbol."},
                "exchange": {"type": "string", "description": "The exchange."},
            },
            "required": ["symbol", "exchange"],
        },
    },
}
CALL_ID = "call_fixture_1"
CALL_ARGS = '{"symbol": "INFY", "exchange": "NSE"}'
TOOL_RESULT = '{"ltp": 1500.5}'

#: A minimal Responses stream, enough for LiteLLM to finish the call.
ANSWER = (
    'event: response.created\ndata: {"type":"response.created","response":{"id":"resp_1",'
    '"object":"response","created_at":1,"status":"in_progress","model":"gpt-5.4","output":[]}}\n\n'
    'event: response.output_text.delta\ndata: {"type":"response.output_text.delta",'
    '"item_id":"msg_1","output_index":0,"content_index":0,"delta":"ok"}\n\n'
    'event: response.completed\ndata: {"type":"response.completed","response":{"id":"resp_1",'
    '"object":"response","created_at":1,"status":"completed","model":"gpt-5.4","output":[{'
    '"type":"message","id":"msg_1","role":"assistant","status":"completed","content":[{'
    '"type":"output_text","text":"ok","annotations":[]}]}],"usage":{"input_tokens":10,'
    '"output_tokens":1,"total_tokens":11}}}\n\n'
)

RECORDED: list[dict] = []


class _Fake(BaseHTTPRequestHandler):
    def do_POST(self) -> None:  # noqa: N802 - http.server's name
        length = int(self.headers.get("content-length") or 0)
        body = self.rfile.read(length)
        RECORDED.append(
            {
                "method": "POST",
                "path": self.path,
                "headers": {k.lower(): v for k, v in self.headers.items()},
                "body": json.loads(body or b"null"),
            }
        )
        payload = ANSWER.encode()
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("content-length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def log_message(self, *args) -> None:
        return None


def _scrub(turn: dict) -> dict:
    volatile = ("host", "content-length", "x-stainless-raw-response")
    headers = {k: v for k, v in sorted(turn["headers"].items()) if k not in volatile}
    return {**turn, "headers": headers}


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    sys.path.insert(0, str(Path(sys.argv[1]).resolve()))
    os.environ["LITELLM_LOCAL_MODEL_COST_MAP"] = "True"

    server = ThreadingHTTPServer(("127.0.0.1", 0), _Fake)
    threading.Thread(target=server.serve_forever, daemon=True).start()

    from importlib.metadata import version

    import litellm
    from services.agent import chatgpt_oauth, chatgpt_plan

    chatgpt_oauth.use_test_issuer(f"http://127.0.0.1:{server.server_address[1]}")
    chatgpt_oauth.access_token = lambda: TOKEN

    def turn(messages: list) -> None:
        stream = litellm.completion(
            **chatgpt_plan.completion_kwargs("chatgpt/gpt-5.4"),
            messages=messages,
            tools=[TOOL],
            tool_choice="auto",
            stream=True,
            stream_options={"include_usage": True},
            reasoning_effort="medium",
        )
        for _ in stream:
            pass

    first = [
        {"role": "system", "content": SYSTEM_PROMPT},
        {"role": "user", "content": USER_MESSAGE},
    ]
    call = {
        "id": CALL_ID,
        "type": "function",
        "function": {"name": "get_quote", "arguments": CALL_ARGS},
    }
    turn(first)
    turn(
        first
        + [
            {"role": "assistant", "content": "", "tool_calls": [call]},
            {
                "role": "tool",
                "content": TOOL_RESULT,
                "tool_call_id": CALL_ID,
                "name": "get_quote",
            },
        ]
    )
    server.shutdown()

    out = {
        "_comment": "Generated by scripts/agent/capture_plan_request.py from the web. Do not edit.",
        "litellm": version("litellm"),
        "inputs": {
            "system": SYSTEM_PROMPT,
            "user": USER_MESSAGE,
            "tool": TOOL,
            "call_id": CALL_ID,
            "call_arguments": CALL_ARGS,
            "tool_result": TOOL_RESULT,
            "reasoning_effort": "medium",
        },
        "first": _scrub(RECORDED[0]),
        "after_tool": _scrub(RECORDED[1]),
    }
    OUT.write_text(json.dumps(out, indent=1, ensure_ascii=False) + "\n")
    print(f"wrote {OUT}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
