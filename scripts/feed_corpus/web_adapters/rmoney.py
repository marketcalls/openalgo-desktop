"""RMoney: its own payload reader, 1501 for LTP and Quote. See xts_family.
Order updates: the interactive socket adapter's `normalize`, whose database
symbol lookup is the glue's (`Glue.to_openalgo_symbol`)."""

from web_adapters.xts_family import XtsGlue, sources
from webkit import Source

ORDERS = "broker/rmoney/streaming/rmoney_order_adapter.py"


class Rmoney(XtsGlue):
    broker = "rmoney"
    prefix = "RMoney"
    sources = [
        *sources("rmoney", "RMoney"),
        Source(
            ORDERS,
            None,
            [
                "_EXCHANGE_MAP",
                "_PRICETYPE_MAP",
                "_PRODUCT_MAP",
                "_STATUS_MAP",
                "_SESSION_ERROR_CODES",
                "_decode",
                "_number",
                "_parse_event_packet",
            ],
        ),
        Source(ORDERS, "RmoneyOrderUpdateAdapter", ["normalize", "_order_fields"]),
    ]
    numeric_instrument_id = True

    def stubs(self):
        return {**super().stubs(), "to_openalgo_symbol": self.to_openalgo_symbol}

    def start(self):
        super().start()
        self.orders = self.new("RmoneyOrderUpdateAdapter", user_id="<USER_ID>")

    def push(self, socket, frame):
        if socket != "orders":
            super().push(socket, frame)
            return
        fields = self.orders.normalize(frame)
        if fields:
            self.order(fields)
