"""Nubra: the whole price adapter (`NubraWebSocketAdapter`, Market Data V2, web
openalgo#2928) from a client's subscribe to what it publishes. Its own
`subscribe`, `unsubscribe`, `_on_updates`, `_send_subscriptions` and
`_read_previous_closes` run on its own per-symbol state (`_Stream`), and the
frames are read by its own `read_frame`. The glue stands in for four things:

- `Batch`, the protobuf class the web builds from the layout in its code
  (`protolite.web_layout`, the protobuf package not being needed here);
- the socket to Nubra (`market_socket.MarketSocket`), which only sends the
  commands `want` works out. A new connection asks for everything again and
  leaves the adapter as it is, so a reconnect changes nothing here;
- the half second timer behind `_schedule_send`: what it would send goes out at
  the end of the step that asked for it;
- the quotes API behind `read_items`: the case's own answer for its path. One
  the case does not give is an error, as a failed request is on the web.

The master lookup of `resolve` reads the case's instruments.

Order updates: the order adapter's `normalize` and its field walker. It
unwraps the frame with protobuf's `Any`, resolves the instrument on the
master contract and maps the exchange; the glue stands in for all three
(lookups on the case's master that follow
`mapping/order_data.py::resolve_instrument` for a cash instrument: the token on
the Nubra exchange first, then the broker symbol).
"""

import json
import threading
import types

import protolite
from webkit import Glue, Source

ADAPTER = "broker/nubra/streaming/nubra_adapter.py"
FRAMES = "broker/nubra/streaming/market_frames.py"
MARKET_DATA = [
    "QUOTES_ENDPOINT", "QUOTES_MAX_ENTRIES", "DEPTH_LEVELS", "NubraMarketDataError", "NubraRequestRefused",
    "Instrument", "resolve", "checked", "_batches", "read_items",
]


class NubraSessionExpired(Exception):
    """`baseurl.NubraSessionExpired`, which no case raises."""


class Nubra(Glue):
    broker = "nubra"
    sources = [
        Source(FRAMES, None, ["Update", "_known", "_levels", "_candle_values", "read_frame"]),
        Source("broker/nubra/api/market_data_v2.py", None, MARKET_DATA),
        Source("broker/nubra/streaming/nubra_mapping.py", None, ["NubraCapabilityRegistry"]),
        Source(
            "websocket_proxy/base_adapter.py",
            "BaseBrokerWebSocketAdapter",
            ["_create_success_response", "_create_error_response"],
        ),
        Source(
            ADAPTER,
            None,
            ["LTP", "_CHANNELS", "_INDEX_CHANNELS", "_QUOTE_FIELDS", "_DAY_FIELDS", "_Stream", "_five"],
        ),
        Source(
            ADAPTER,
            "NubraWebSocketAdapter",
            ["subscribe", "unsubscribe", "_send_subscriptions", "_read_previous_closes", "_on_updates", "_publish"],
        ),
        Source(
            "broker/nubra/streaming/nubra_order_adapter.py",
            None,
            ["_STATUS_MAP", "_ACTION_MAP", "_PRICETYPE_MAP", "_PRODUCT_MAP", "_decode_fields", "_first", "_first_str"],
        ),
        Source("broker/nubra/streaming/nubra_order_adapter.py", "NubraOrderUpdateAdapter", ["normalize"]),
    ]

    def __init__(self, web_root, case):
        # The quotes API's answers, by path.
        self.answers = {}
        super().__init__(web_root, case)

    def stubs(self):
        def get_token(symbol, exchange):
            row = self.master.by_symbol(symbol, exchange)
            return row["token"] if row else None

        def get_api_response(endpoint, _token, _method, _body):
            answer = self.answers.get(endpoint.split("?")[0])
            if answer is None:
                raise ConnectionError(f"the case gives no answer for {endpoint}")
            return json.loads(answer)

        def resolve_instrument(brexchange, derivative_type=None, ref_id=None, broker_symbol=None):
            ex = str(brexchange or "").strip().upper()
            row = (ref_id and self.master.by_token(str(ref_id), ex)) or (
                broker_symbol and self.master.by_brsymbol(broker_symbol, ex))
            return (row["symbol"], ex) if row else (None, None)

        return {
            "Batch": protolite.web_layout(self.web_root, FRAMES).Batch,
            "get_token": get_token,
            "get_api_response": get_api_response,
            "NubraSessionExpired": NubraSessionExpired,
            "ProtoAny": protolite.layout("any_pb2", {"Any": ["type_url string", "value bytes"]}).Any,
            "resolve_instrument": resolve_instrument,
            "map_exchange": lambda ex, dt=None: str(ex or "").upper(),
        }

    def start(self):
        # The adapter's `from broker.nubra.api import market_data_v2 as v2`.
        self.web["v2"] = types.SimpleNamespace(**{name: self.web[name] for name in MARKET_DATA})
        self.due = False
        replies = self.new("BaseBrokerWebSocketAdapter")
        self.ad = self.new(
            "NubraWebSocketAdapter",
            _create_success_response=replies._create_success_response,
            _create_error_response=replies._create_error_response,
            publish_market_data=self.publish,
            _socket=types.SimpleNamespace(want=lambda _channels: None),
            _state=threading.Lock(),
            _publishing=threading.Lock(),
            _streams={},
            _by_item={},
            _to_greet=set(),
            _timer=None,
            _schedule_send=self._schedule_send,
            _read_token=lambda: "session",
        )
        self.orders = self.new("NubraOrderUpdateAdapter")

    def _schedule_send(self):
        self.due = True

    def _send(self):
        """The timer `_schedule_send` started, over."""
        while self.due:
            self.due = False
            self.ad._send_subscriptions()

    def serve(self, method, path, body):
        self.answers[path.split("?")[0]] = body

    def subscribe(self, row, mode, depth):
        reply = self.ad.subscribe(row["symbol"], row["exchange"], mode, depth)
        self._send()
        return reply

    def unsubscribe(self, row, mode, depth):
        reply = self.ad.unsubscribe(row["symbol"], row["exchange"], mode)
        self._send()
        return reply

    def push(self, socket, frame):
        if socket == "orders":
            fields = self.orders.normalize(frame)
            if fields:
                self.order(fields)
        elif isinstance(frame, bytes):
            self.ad._on_updates(self.web["read_frame"](frame))
            self._send()
