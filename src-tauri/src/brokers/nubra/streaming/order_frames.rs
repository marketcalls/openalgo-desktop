//! The binary frames of Nubra's order update socket (web
//! `streaming/nubra_order_adapter.py`): an outer `google.protobuf.Any` whose
//! `value` is an inner `Any`, whose type names `NubraToClientIntentUpdate`.
//! That message is published in Nubra's documentation only, so the fields
//! OpenAlgo needs are read straight from the wire. Prices are paise.

use super::super::mapping;
use crate::brokers::common::streaming::OrderUpdate;
use crate::brokers::common::symbols::SymbolResolver;
use std::collections::HashMap;

/// `google.protobuf.Any`.
#[derive(Clone, PartialEq, Eq, ::prost::Message)]
struct Any {
    #[prost(string, tag = "1")]
    type_url: String,
    #[prost(bytes = "vec", tag = "2")]
    value: Vec<u8>,
}

/// Unwrap Any-in-Any; `(inner type_url, inner value)`.
fn unwrap_any(raw: &[u8]) -> Option<(String, Vec<u8>)> {
    use prost::Message as _;
    let outer = Any::decode(raw).ok()?;
    let inner = Any::decode(outer.value.as_slice()).ok()?;
    Some((inner.type_url, inner.value))
}

/// `NubraIntentOrderStatus` -> OpenAlgo status (web `_STATUS_MAP`).
pub(super) fn order_status(code: i64) -> &'static str {
    match code {
        2 => "complete",
        3 => "rejected",
        4 => "trigger pending",
        5 => "cancelled",
        6 => "expired",
        _ => "open",
    }
}

/// Decode one `NubraToClientIntentUpdate` frame (web
/// `NubraOrderUpdateAdapter.normalize`). Field numbers:
/// update.1 = response; response.1 intentOrderId, 2 status, 7 deliveryType
/// (1 CNC, 2 MIS), 8 priceType (1 LIMIT, 2 MARKET), 13 orderQty,
/// 14 filledQty, 17 price (paise), 18 average (paise), 19 tradeFill{2 price},
/// 25 refData{1 ref_id, 5 stock_name, 10 exchange, 11 derivativeType},
/// 29 side (1 BUY, 2 SELL), 31 rejection reason.
pub(super) fn decode_order_update(raw: &[u8], symbols: &SymbolResolver) -> Option<OrderUpdate> {
    let (url, value) = unwrap_any(raw)?;
    if !url.ends_with("NubraToClientIntentUpdate") {
        return None;
    }
    let update = decode_fields(&value)?;
    let resp_bytes = first_bytes(&update, 1).filter(|b| !b.is_empty())?;
    let resp = decode_fields(resp_bytes)?;
    let status = order_status(first_int(&resp, 2));
    let (mut symbol, mut exchange) = (String::new(), String::new());
    if let Some(rd) = first_bytes(&resp, 25).and_then(decode_fields) {
        let bs = first_str(&rd, 5);
        let ex = first_str(&rd, 10);
        let dt = first_str(&rd, 11);
        let rid = first_int(&rd, 1);
        let rid = if rid != 0 {
            rid.to_string()
        } else {
            String::new()
        };
        match mapping::resolve_instrument(symbols, &ex, &dt, &rid, &bs) {
            Some((s, e)) => {
                symbol = s;
                exchange = e;
            }
            None => {
                tracing::warn!("Nubra order update is not in the master contract");
                symbol = bs;
                exchange = mapping::map_exchange(&ex, &dt);
            }
        }
    }
    let qty = first_int(&resp, 13);
    let filled = first_int(&resp, 14);
    let mut avg = first_int(&resp, 18);
    if let Some(fill) = first_bytes(&resp, 19).and_then(decode_fields) {
        let p = first_int(&fill, 2);
        if p != 0 {
            avg = p;
        }
    }
    let oid = first_int(&resp, 1);
    Some(OrderUpdate {
        orderid: if oid != 0 {
            oid.to_string()
        } else {
            String::new()
        },
        symbol,
        exchange,
        action: match first_int(&resp, 29) {
            1 => "BUY",
            2 => "SELL",
            _ => "",
        }
        .to_string(),
        quantity: qty,
        price: first_int(&resp, 17) as f64 / 100.0,
        trigger_price: 0.0,
        pricetype: match first_int(&resp, 8) {
            1 => "LIMIT",
            2 => "MARKET",
            _ => "",
        }
        .to_string(),
        product: match first_int(&resp, 7) {
            1 => "CNC",
            2 => "MIS",
            _ => "",
        }
        .to_string(),
        order_status: status.to_string(),
        filled_quantity: filled,
        pending_quantity: (qty - filled).max(0),
        average_price: avg as f64 / 100.0,
        rejection_reason: if status == "rejected" {
            first_str(&resp, 31)
        } else {
            String::new()
        },
        ..OrderUpdate::default()
    })
}

/// A raw protobuf field value.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Wire {
    Varint(u64),
    Bytes(Vec<u8>),
    Fixed(u64),
}

/// Minimal wire walker: field number -> raw values, in order. `None` on a
/// truncated or unsupported encoding (the frame is skipped).
pub(super) fn decode_fields(buf: &[u8]) -> Option<HashMap<u32, Vec<Wire>>> {
    fn varint(buf: &[u8], pos: &mut usize) -> Option<u64> {
        let mut result: u64 = 0;
        let mut shift = 0u32;
        loop {
            let b = *buf.get(*pos)?;
            *pos += 1;
            if shift < 64 {
                result |= u64::from(b & 0x7f) << shift;
            }
            if b & 0x80 == 0 {
                return Some(result);
            }
            shift += 7;
            if shift > 70 {
                return None;
            }
        }
    }
    let mut out: HashMap<u32, Vec<Wire>> = HashMap::new();
    let mut i = 0usize;
    while i < buf.len() {
        let tag = varint(buf, &mut i)?;
        let field = u32::try_from(tag >> 3).ok()?;
        let value = match tag & 7 {
            0 => Wire::Varint(varint(buf, &mut i)?),
            1 => {
                let b: [u8; 8] = buf.get(i..i + 8)?.try_into().ok()?;
                i += 8;
                Wire::Fixed(u64::from_le_bytes(b))
            }
            2 => {
                let len = usize::try_from(varint(buf, &mut i)?).ok()?;
                let end = i.checked_add(len)?;
                let b = buf.get(i..end)?.to_vec();
                i = end;
                Wire::Bytes(b)
            }
            5 => {
                let b: [u8; 4] = buf.get(i..i + 4)?.try_into().ok()?;
                i += 4;
                Wire::Fixed(u64::from(u32::from_le_bytes(b)))
            }
            _ => return None,
        };
        out.entry(field).or_default().push(value);
    }
    Some(out)
}

/// First integer value of a field (0 when absent).
pub(super) fn first_int(f: &HashMap<u32, Vec<Wire>>, n: u32) -> i64 {
    match f.get(&n).and_then(|v| v.first()) {
        Some(Wire::Varint(x)) | Some(Wire::Fixed(x)) => *x as i64,
        _ => 0,
    }
}

/// First length-delimited value of a field.
fn first_bytes(f: &HashMap<u32, Vec<Wire>>, n: u32) -> Option<&[u8]> {
    match f.get(&n).and_then(|v| v.first()) {
        Some(Wire::Bytes(b)) => Some(b.as_slice()),
        _ => None,
    }
}

/// First string value of a field (empty when absent).
pub(super) fn first_str(f: &HashMap<u32, Vec<Wire>>, n: u32) -> String {
    first_bytes(f, n)
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .unwrap_or_default()
}
