"""Dhan: the 5-depth, 20-depth and 200-depth feed parsers and the adapter's
handlers, and the order-update adapter's normaliser, with the state
test/test_dhan_quote_feed.py and test/test_dhan_depth200.py build.

A 200-level book has a parser, and at Dhan a connection, of its own, and at
most `MAX_SUBSCRIPTIONS_200_DEPTH` are open; one Dhan ended for good moves to
20 levels as the adapter's fallback monitor moves it
(`_perform_fallback_to_20depth`), here with the packet that ended it.

`to_openalgo_symbol` reads the database; the glue's stand-in does the same
lookups on the case's symbol master (`Glue.to_openalgo_symbol`).
"""

from webkit import Glue, Source


class Dhan(Glue):
    broker = "dhan"
    sources = [
        Source("broker/dhan/streaming/dhan_mapping.py", "DhanExchangeMapper"),
        Source(
            "broker/dhan/streaming/dhan_websocket.py",
            "DhanWebSocket",
            [
                "_parse_binary_message",
                "_parse_regular_message",
                "_parse_20_depth_message",
                "_parse_ticker_packet",
                "_parse_quote_packet",
                "_parse_oi_packet",
                "_parse_prev_close_packet",
                "_parse_full_packet",
                "_parse_20_depth_packet",
                "_handle_disconnect_packet",
            ],
        ),
        Source(
            "broker/dhan/streaming/dhan_depth200.py",
            "DhanDepth200WebSocket",
            ["_parse_binary_message", "_handle_disconnect_packet"],
        ),
        Source("broker/dhan/streaming/dhan_mapping.py", "DhanCapabilityRegistry"),
        Source(
            "broker/dhan/streaming/dhan_adapter.py",
            "DhanWebSocketAdapter",
            [
                "_on_data_5depth",
                "_on_data_20depth",
                "_on_data_200depth",
                "_split_depth_suffix",
                "_names_of",
                "_prev_close_key",
                "_normalize_5depth_data",
            ],
        ),
        Source(
            "broker/dhan/streaming/dhan_order_adapter.py",
            None,
            ["_STATUS_MAP", "_PRODUCT_MAP", "_PRICETYPE_MAP", "_ACTION_MAP", "_EXCHANGE_SEGMENT_MAP", "_field"],
        ),
        Source("broker/dhan/streaming/dhan_order_adapter.py", "DhanOrderUpdateAdapter", ["normalize"]),
    ]

    def stubs(self):
        return {"to_openalgo_symbol": self.to_openalgo_symbol}

    def start(self):
        self.ad = self.new(
            "DhanWebSocketAdapter",
            subscriptions_5depth={},
            subscriptions_20depth={},
            subscriptions_200depth={},
            depth_20_accumulator={},
            depth_20_timeouts={},
            depth_20_data_received={},
            prev_close_data={},
            publish_market_data=self.publish,
        )
        self.ws = self.new("DhanWebSocket", is_20_depth=False, on_data=self.ad._on_data_5depth)
        self.ws20 = self.new("DhanWebSocket", is_20_depth=True, on_data=self.ad._on_data_20depth)
        self.orders = self.new("DhanOrderUpdateAdapter")

    def row(self, symbol, exchange):
        """The plain symbol's row, under the name the client uses."""
        row = self.master.by_symbol(self.ad._split_depth_suffix(symbol)[0], exchange)
        return row and dict(row, symbol=symbol)

    def levels(self, row, mode, depth):
        """The socket a subscription goes to, by its levels: 20 or 200 for a
        Depth one on NSE or NFO at that depth, asked for or in the name; 20
        for a 200-level one past the connections allowed."""
        depth = self.ad._split_depth_suffix(row["symbol"])[1] or depth
        if mode != 3 or depth not in (20, 200) or row["exchange"] not in ("NSE", "NFO"):
            return 5
        room = self.web["DhanCapabilityRegistry"].MAX_SUBSCRIPTIONS_200_DEPTH
        return 20 if depth == 200 and len(self.ad.subscriptions_200depth) >= room else depth

    def held(self, levels):
        return getattr(self.ad, f"subscriptions_{levels}depth")

    def subscribe(self, row, mode, depth):
        symbol, exchange, token = row["symbol"], row["exchange"], str(row["token"])
        sub = {"symbol": symbol, "exchange": exchange, "token": token, "mode": mode}
        levels = self.levels(row, mode, depth)
        if levels == 200:
            sub["client"] = self.new(
                "DhanDepth200WebSocket",
                instrument={"SecurityId": token},
                book={},
                running=True,
                ws=None,
                on_data=lambda _, book: self.ad._on_data_200depth(symbol, exchange, book),
            )
        elif levels == 20:
            sub["depth_level"] = 20
        self.held(levels)[f"{symbol}_{exchange}_{mode}_{levels}"] = sub

    def unsubscribe(self, row, mode, depth):
        for levels in (5, 20, 200):
            self.held(levels).pop(f"{row['symbol']}_{row['exchange']}_{mode}_{levels}", None)
        if not self.ad.subscriptions_5depth:
            self.ad.prev_close_data.clear()

    def push_200(self, frame):
        """A 200-level frame, to the parser of the instrument it names; a
        connection Dhan ended for good leaves its book to 20 levels."""
        for key, sub in list(self.ad.subscriptions_200depth.items()):
            sub["client"]._parse_binary_message(frame)
            if not sub["client"].running:
                del self.ad.subscriptions_200depth[key]
                kept = {k: sub[k] for k in ("symbol", "exchange", "token", "mode")}
                self.ad.subscriptions_20depth[key.replace("_3_200", "_3_20")] = dict(kept, depth_level=20)

    def reconnect(self, socket):
        # web openalgo#2377: the stored previous close goes with the socket.
        if socket == "main":
            self.ad.prev_close_data.clear()

    def push(self, socket, frame):
        if socket == "orders":
            fields = self.orders.normalize(frame)
            if fields:
                self.order(fields)
        elif socket == "depth200":
            self.push_200(frame)
        elif isinstance(frame, bytes):
            (self.ws20 if socket == "depth" else self.ws)._parse_binary_message(frame)
