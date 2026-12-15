# SyntheticFuture

Work out the synthetic future price of an underlying for one expiry from its
ATM call and put (put-call parity). The answer is flat: there is no `data`
wrapper.

## Endpoint URL

```http
POST http://127.0.0.1:5000/api/v1/syntheticfuture
```

## Sample API Request

```json
{
  "apikey": "<APIKEY>",
  "underlying": "NIFTY",
  "exchange": "NSE_INDEX",
  "expiry_date": "06OCT26"
}
```

## Sample cURL Request

```bash
curl -X POST http://127.0.0.1:5000/api/v1/syntheticfuture \
  -H 'Content-Type: application/json' \
  -d '{
  "apikey": "<APIKEY>",
  "underlying": "NIFTY",
  "exchange": "NSE_INDEX",
  "expiry_date": "06OCT26"
}'
```

## Sample API Response

```json
{
  "status": "success",
  "underlying": "NIFTY",
  "underlying_ltp": 22421.95,
  "expiry": "06OCT26",
  "atm_strike": 22400.0,
  "synthetic_future_price": 22453.35,
  "forward_source": "atm_pair"
}
```

## Request Body

| Parameter | Description | Mandatory/Optional | Default Value |
|-----------|-------------|-------------------|---------------|
| apikey | Your OpenAlgo API key | Mandatory | - |
| underlying | Underlying, for example `NIFTY`, `BANKNIFTY`, `SENSEX` | Mandatory | - |
| exchange | Exchange of the underlying, for example `NSE_INDEX`, `BSE_INDEX`, `NSE`, `MCX` | Mandatory | - |
| expiry_date | Expiry in `DDMMMYY` form, for example `06OCT26` (no dashes) | Mandatory | - |

## Response Fields

| Field | Type | Description |
|-------|------|-------------|
| status | string | "success" or "error" |
| underlying | string | The underlying, as sent |
| underlying_ltp | number | The price the ATM strike was worked out from |
| expiry | string | The expiry, as sent |
| atm_strike | number | The ATM strike used |
| synthetic_future_price | number | ATM strike + call price - put price, rounded to two decimals |
| forward_source | string | Where the price came from: `atm_pair` (the ATM call and put, which agree with the underlying or with most of the strikes around them), `atm_pair_unconfirmed` (the ATM call and put, away from the underlying with too few priced strikes around them to confirm or outvote them) or `strikes_around_atm` (most of the strikes around the ATM pair agree with one another and not with it, or it has no traded price, and their median is the price) |

## Formula

```
Synthetic Future Price = ATM Strike + ATM Call LTP - ATM Put LTP
```

The ATM strike is the listed strike nearest the underlying's price, chosen
the same way as in [OptionSymbol](./optionsymbol.md).

### Example Calculation

```
Spot (underlying_ltp): 22421.95
ATM strike:            22400
ATM call LTP:          156.95
ATM put LTP:           103.60

Synthetic future = 22400 + 156.95 - 103.60 = 22453.35
Basis            = 22453.35 - 22421.95   =    31.40 points
```

A positive basis is the cost of carry; near expiry the synthetic future moves
towards the spot price.

On an exchange with no spot (MCX, CDS) the ATM strike is found from the future
this expiry's options are written on: the first future that expires on or
after the option, not the near month.

### The ATM pair is checked before it is returned

Every Greek of the expiry is priced off this number, so one stale or wrong
price in the ATM pair moves all of them. The pair is replaced only on evidence
that it is wrong, by the same rule as the [option chain](optionchain.md):

- A price no more than 2% below the underlying LTP, or 2% plus 10% a year of
  carry for the time left to expiry above it, is returned as it is, from the
  same two quotes as before.
- One further away is a far expiry's carry, an MCX month quoted beside another
  month's future, or a bad quote, so the call and put of the two strikes either
  side are quoted as well (one more multiquote request). When most of the
  priced pairs, the ATM pair counted, agree with one another within 2% and not
  with the ATM pair, their median is returned and `forward_source` is
  `strikes_around_atm`.
- Anything short of that, a lone ATM pair, a tie or a failed quote of the
  strikes around it included, returns the ATM pair's own price: too little to
  judge it by is never a reason to replace it. `forward_source` is
  `atm_pair_unconfirmed` unless most of the priced pairs agree with it.
- An ATM call or put with no traded price (an LTP of 0) is never read as a
  price of zero. The two strikes either side are quoted, and when two or more
  of them agree with one another within 2% and are most of those priced, their
  median is returned and `forward_source` is `strikes_around_atm`, provided it
  sits no more than 2% below the underlying LTP or 2% plus carry above it: an
  untraded ATM leg marks a thin chain, where the strikes around it may all
  hold an old price. Otherwise the request is refused with a 404 whose body
  carries `underlying_ltp`, the price the ATM strike was found from (spot, or
  the future of the option's own contract month on MCX and CDS).

## Errors

| HTTP | Body | Cause and fix |
|------|------|---------------|
| 400 | `{"status": "error", "message": "Validation error", "errors": {...}}` | A field is missing or not valid. |
| 403 | `Invalid openalgo apikey` | The key is wrong, or no broker is logged in. |
| 404 | `No strikes found for NIFTY expiring 06-OCT-26. Please check expiry date or update master contract.` | No contracts for that expiry (for example a dashed date). |
| 404 | `Option symbol ... not found in NFO. Symbol may not exist or master contract needs update.` | The ATM call or put is not in the master contract. |
| 404 | `{"status": "error", "message": "The ATM call or put of NIFTY 06OCT26 has no traded price and the strikes around it give no forward the underlying price supports, so its synthetic future cannot be worked out. Use the listed future's price for this expiry.", "underlying_ltp": 22421.95}` | The ATM call or put has not traded and the strikes around it cannot stand in. |
| 404 | `No CRUDEOIL futures contract on MCX expires on or after 17NOV26, so there is no contract to price a 17NOV26 option against. Check the expiry, or re-download the master contract.` | On MCX or CDS, no future outlives the option. |
| 500 | `Could not fetch LTP for Call option: NIFTY06OCT2622400CE` | The broker sent no quote for the ATM call (the same for the put). |
| 400 or 500 | `Failed to fetch LTP for NIFTY. <reason>` | The underlying's quote failed. |

## Notes

- Prices come from your broker, also in analyzer mode.
- An option with a last price of 0 counts as having no traded price; see
  above for what stands in for it.
- [OptionGreeks](./optiongreeks.md) and [OptionChain](./optionchain.md) price
  their Greeks against this same forward.

## Use Cases

- **Arbitrage**: compare with the traded future
- **Fair value**: is the future rich or cheap?
- **Options pricing**: the forward for Greeks

---

**Back to**: [API Documentation](../README.md)
