# Nubra's carried F&O positions, a fix to carry to OpenAlgo web (2026-12-29)

Found in the desktop's review before 1.0.16. The desktop had it too and is
fixed. It was found by reading the code; nothing was tried on a signed-in
account. Lines are from the web at 3f4c71e0f.

Nubra's API has one word, `CNC`, for every position that is carried. An NFO,
BFO or MCX order with product NRML is sent as `CNC`
(`broker/nubra/mapping/transform_data.py`, `map_order_delivery_type`) and its
position, order and trade read back as `CNC` (`reverse_map_product_type`,
`streaming/nubra_order_adapter.py:49`). Whatever then looks for the NRML
position compares the two words as they are and finds none:

1. **A smart order buys again.** `get_open_position`
   (`broker/nubra/api/order_api.py:275`) answers `"0"` for NRML. A strategy that
   asks for `position_size` 65 while it holds 65 buys 65 more, each time, and one
   that asks for 0 with a quantity places its own order instead of closing.
2. **A scalping stop goes without an order.** `_live_net_qty`
   (`services/scalping_risk_monitor_service.py:640`) answers 0, and at 0 the
   monitor clears the stop as "already flat". The position is open without one.
3. **Close All of the scalping page leaves it out** (`blueprints/scalping.py:872`)
   and still answers success.
4. **`/api/v1/openposition` answers 0** (`services/openposition_service.py`), so a
   Flow or a client that checks the position before it trades sees none.

The fix here: off NSE, BSE and CRYPTO, NRML and CNC are the same position, MIS
never is, in one function that every such comparison uses
(`position_product` in `src-tauri/src/brokers/common/mapping.rs`,
`src/lib/positionProduct.ts`). The position book keeps showing Nubra's word, as
the web's does. In the desktop's adapters, which follow the web's, Nubra is the
only broker that reads an NRML position back as CNC.
