# Motilal Oswal's one F&O product, a fix to carry to OpenAlgo web (2026-12-29)

Found in the desktop's review before 1.0.16. The desktop had it too, also in
1.0.15, and is fixed. It was found by reading the code; nothing was tried on a
signed-in account. Lines are from the web at d043002c9.

The web sends every F&O order to Motilal Oswal as `NORMAL`, whatever its product,
and reads `NORMAL` back as NRML (`broker/motilal/mapping/transform_data.py`,
`map_product_type` and `reverse_map_product_type`, which say so). The mapping is
the broker's and stays. But an MIS order is an NRML position from then on, and
what looks for an MIS row finds none:

1. **A scalping stop on MIS goes without an order.** `read_open_quantity`
   (`services/scalping_exit.py:564`) compares the product as it is and answers 0,
   and at 0 the monitor removes the stop with "The position is closed."
   (`services/scalping_risk_monitor_service.py`, `_finish_flat`; only a position
   that was opened in the last minutes gets a warning). The position is open, with
   nothing watching it, and it is carried to the next day.
2. **The scalping page does not list the position**, as its list has MIS, and Close
   All leaves it out (`blueprints/scalping.py`, `close_all`).
3. **`/api/v1/openposition` answers 0 for MIS** (`services/openposition_service.py`),
   so a Flow or a client that checks its MIS position before it trades sees none.
   Smart orders are right: `get_open_position` compares Motilal's own word.

The page offers MIS beside NRML (`frontend/src/pages/Scalping.tsx`); NRML is what
it starts with, so a trader has to choose MIS to meet this.

The fix here: the adapter names the product under which its books show an order
(`Broker::book_product`). In Live, the scalping page offers NRML only and an MIS
order is refused before it is sent; the checks of lost orders and the Stop of an
OpenScript run look under NRML. The third point is left as on the web, so that a
client gets the same answer from both.
