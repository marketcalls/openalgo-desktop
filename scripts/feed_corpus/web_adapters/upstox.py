"""Upstox: the adapter's own `subscribe` and `unsubscribe`, with the depth
they grant (30 levels on NSE and NFO within the connection's 50 keys, else 5)
and its per-instrument merge and payload builder (`_on_market_data`,
`_process_feed`, `_merge_feed`, `_build_payload`, the CAS extras), fed the
dict `MessageToDict` makes of each protobuf frame (`web_adapters/
upstox_proto.py`, since the protobuf package is not needed here); and the
order adapter's normaliser.

The socket client is a stand-in that is always open and sends nothing; the
batch the adapter's timer would send is sent as soon as it is asked for. A
dropped socket (`reconnect`) runs the adapter's `_on_close` and `_on_connect`:
the merged snapshot stays, and a close before any 30-level tick turns the
session to 5 levels. The order adapter reads the OpenAlgo symbol with `database.token_db.get_symbol`, imported
inside `normalize`; the glue puts a stand-in module there that looks the
token up on the case's master.
"""

import sys
import types

from web_adapters.upstox_proto import feed_response
from webkit import Glue, Source


class _OpenClient:
    """An open socket client that sends nothing."""

    _connected = True
    running = True

    def subscribe(self, _keys, _mode):
        return True

    def unsubscribe(self, _keys):
        return True


class Upstox(Glue):
    broker = "upstox"
    sources = [
        Source("websocket_proxy/base_adapter.py", "BaseBrokerWebSocketAdapter",
               ["_create_success_response", "_create_error_response"]),
        Source("broker/upstox/streaming/upstox_client.py", "UpstoxWebSocketClient", []),
        Source(
            "broker/upstox/streaming/upstox_adapter.py",
            "UpstoxWebSocketAdapter",
            [
                "subscribe",
                "unsubscribe",
                "_process_batch_subscriptions",
                "_create_instrument_key",
                "_get_upstox_mode",
                "_grant_depth_level",
                "_needed_upstox_mode",
                "_group_keys_by_mode",
                "_on_connect",
                "_on_close",
                "_note_d30_sent",
                "_create_topic",
                "_on_market_data",
                "_process_feed",
                "_full_feed_body",
                "_merge_feed",
                "_quote_fields",
                "_build_payload",
                "_extract_tick_ltpc",
                "_read_optional_double",
                "_extract_cas_fields",
            ],
        ),
        Source("broker/upstox/streaming/upstox_order_adapter.py", None, ["_STATUS_MAP", "_PRODUCT_MAP"]),
        Source("broker/upstox/streaming/upstox_order_adapter.py", "UpstoxOrderUpdateAdapter", ["normalize"]),
    ]

    def stubs(self):
        glue = self

        class SymbolMapper:
            @staticmethod
            def get_token_from_symbol(symbol, exchange):
                row = glue.master.by_symbol(symbol, exchange)
                return {"token": row["token"], "brexchange": row["brexchange"]} if row else None

        return {"SymbolMapper": SymbolMapper}

    def start(self):
        self.ad = self.new(
            "UpstoxWebSocketAdapter",
            ws_client=_OpenClient(),
            connected=True,
            running=True,
            subscriptions={},
            subscription_queue=[],
            batch_timer=None,
            _batch_generation=0,
            _depth_downgrade_warned=False,
            _d30_pending=False,
            _d30_confirmed=False,
            _d30_refused=False,
            _snapshots={},
            market_status={},
            publish_market_data=self.publish,
        )
        base = self.web["BaseBrokerWebSocketAdapter"]
        for name in ("_create_success_response", "_create_error_response"):
            setattr(self.ad, name, types.MethodType(getattr(base, name), self.ad))
        self.ad._start_batch_timer = self.ad._process_batch_subscriptions
        self.orders = self.new("UpstoxOrderUpdateAdapter")
        db = types.ModuleType("database")
        token_db = types.ModuleType("database.token_db")

        def get_symbol(token, exchange):
            row = self.master.by_token(token, exchange)
            return row["symbol"] if row else None

        token_db.get_symbol = get_symbol
        db.token_db = token_db
        sys.modules.setdefault("database", db)
        sys.modules["database.token_db"] = token_db

    def subscribe(self, row, mode, depth):
        return self.ad.subscribe(row["symbol"], row["exchange"], mode, depth)

    def unsubscribe(self, row, mode, depth):
        return self.ad.unsubscribe(row["symbol"], row["exchange"], mode)

    def reconnect(self, socket):
        if socket == "main":
            self.ad._on_close()
            self.ad._on_connect()

    def push(self, socket, frame):
        if socket == "orders":
            fields = self.orders.normalize(frame)
            if fields:
                self.order(fields)
        elif isinstance(frame, bytes):
            self.ad._on_market_data(feed_response(frame))
