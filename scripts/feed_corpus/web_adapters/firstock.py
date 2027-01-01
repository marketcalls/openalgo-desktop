"""Firstock: the socket client's message handler (the login answer, V1 flat
and V2 `{"EX:TOKEN": {...}}` ticks), the adapter's snapshot merge, depth
filter, per-mode normaliser and fan-out, and the order-update adapter's
normaliser with its read of the order book.

State as `FirstockWebSocketAdapter.subscribe` keeps it (firstock_adapter.py:
262-274): one subscription per OpenAlgo symbol, exchange and mode, with the
master's broker exchange and token, and the same ones by scrip
(`_subscriptions_by_scrip`, openalgo#3009); the snapshot is keyed by
`brexchange:token` (#1732) and dropped once nothing holds the scrip
(firstock_adapter.py:352-364). The web keeps the snapshots and the
subscriptions across a reconnect and subscribes again after the next login
answer (`_resubscribe_all`, `_process_pending_subscriptions`).

A completed order whose update has no price is priced from the REST order
book (`_fill_from_order_book`); offline that read is served `ORDER_BOOK`.
"""

import threading

from webkit import Glue, Source

# The REST order book `_fill_from_order_book` reads: the case module serves
# the desktop the same one (tests/it/feed_corpus/firstock.rs `order_book`).
ORDER_BOOK = {
    "status": "success",
    "data": [
        {"orderNumber": "26123100010262", "quantity": "10", "fillShares": "10", "averagePrice": "76.95"},
    ],
}


class Firstock(Glue):
    broker = "firstock"
    sources = [
        Source("broker/firstock/streaming/firstock_websocket.py", "FirstockWebSocket", ["_on_message"]),
        Source(
            "broker/firstock/streaming/firstock_adapter.py",
            "FirstockWebSocketAdapter",
            [
                "_on_data",
                "_update_market_snapshot",
                "_filter_depth_data",
                "_process_market_data",
                "_normalize_market_data",
                "_extract_depth_data",
                "_process_order_update",
                "_process_position_update",
            ],
        ),
        Source(
            "broker/firstock/streaming/firstock_order_adapter.py",
            None,
            ["_STATUS_MAP", "_PRICETYPE_MAP", "_ACTION_MAP", "_status_text", "_product", "_number", "_amounts", "_decode"],
        ),
        Source(
            "broker/firstock/streaming/firstock_order_adapter.py",
            "FirstockOrderUpdateAdapter",
            ["_read_answer", "_stand_down_after_auth_failure", "normalize", "_fill_from_order_book"],
        ),
    ]

    def stubs(self):
        return {"to_openalgo_symbol": self.to_openalgo_symbol, "get_order_book": lambda _auth: ORDER_BOOK}

    def start(self):
        self.ad = self.new(
            "FirstockWebSocketAdapter",
            subscriptions={},
            _subscriptions_by_scrip={},
            market_snapshots={},
            publish_market_data=self.publish,
        )
        self.ws = self.new(
            "FirstockWebSocket",
            authenticated=False,
            is_running=True,
            user_id="AB1234",
            auth_token="jk",
            on_data=self.ad._on_data,
            on_message=None,
            _shutdown_event=threading.Event(),
            _process_pending_subscriptions=lambda: None,
            _safe_close_wsapp=lambda reason="": None,
        )
        self.orders = self.new("FirstockOrderUpdateAdapter", user_id="<USER_ID>", jkey="jk", _ws=None)

    @staticmethod
    def key(row, mode):
        return f"{row['symbol']}_{row['exchange']}_{mode}"

    def subscribe(self, row, mode, depth):
        scrip = f"{row['brexchange']}:{row['token']}"
        key = self.key(row, mode)
        self.ad.subscriptions[key] = {
            "symbol": row["symbol"],
            "exchange": row["exchange"],
            "brexchange": row["brexchange"],
            "token": str(row["token"]),
            "subscription_token": scrip,
            "mode": mode,
            "depth_level": depth,
        }
        self.ad._subscriptions_by_scrip.setdefault(scrip, {})[key] = self.ad.subscriptions[key]

    def unsubscribe(self, row, mode, depth):
        key = self.key(row, mode)
        sub = self.ad.subscriptions.pop(key, None)
        if not sub:
            return
        scrip = sub["subscription_token"]
        self.ad._subscriptions_by_scrip[scrip].pop(key)
        if not self.ad._subscriptions_by_scrip[scrip]:
            del self.ad._subscriptions_by_scrip[scrip]
            self.ad.market_snapshots.pop(scrip, None)

    def reconnect(self, socket):
        if socket != "orders":
            self.ws.authenticated = False

    def push(self, socket, frame):
        if socket != "orders":
            self.ws._on_message(None, frame)
            return
        fields = self.orders.normalize(frame)
        if fields:
            self.order(fields)
