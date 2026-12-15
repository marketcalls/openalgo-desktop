# OptionGreeks

Work out implied volatility and the Greeks (delta, gamma, theta, vega, rho)
of one option. The answer is flat: there is no `data` wrapper.

## Endpoint URL

```http
POST http://127.0.0.1:5000/api/v1/optiongreeks
```

## Sample API Request

```json
{
  "apikey": "<APIKEY>",
  "symbol": "NIFTY06OCT2622400CE",
  "exchange": "NFO",
  "interest_rate": 6.5,
  "underlying_symbol": "NIFTY",
  "underlying_exchange": "NSE_INDEX"
}
```

## Sample cURL Request

```bash
curl -X POST http://127.0.0.1:5000/api/v1/optiongreeks \
  -H 'Content-Type: application/json' \
  -d '{
  "apikey": "<APIKEY>",
  "symbol": "NIFTY06OCT2622400CE",
  "exchange": "NFO",
  "interest_rate": 6.5,
  "underlying_symbol": "NIFTY",
  "underlying_exchange": "NSE_INDEX"
}'
```

## Sample API Response

```json
{
  "status": "success",
  "symbol": "NIFTY06OCT2622400CE",
  "exchange": "NFO",
  "underlying": "NIFTY",
  "strike": 22400.0,
  "option_type": "CE",
  "expiry_date": "06-Oct-2026",
  "days_to_expiry": 3.2468,
  "spot_price": 22453.35,
  "option_price": 156.95,
  "interest_rate": 6.5,
  "implied_volatility": 15.24,
  "greeks": {
    "delta": 0.5682,
    "gamma": 0.001217,
    "theta": -19.4964,
    "vega": 8.3186,
    "rho": -0.013961
  }
}
```

`expiry_date` here is `DD-Mon-YYYY` (`06-Oct-2026`), a different form from
the `DDMMMYY` used in requests and the `DD-MMM-YY` of [Expiry](../symbol-services/expiry.md).

## Request Body

| Parameter | Description | Mandatory/Optional | Default Value |
|-----------|-------------|-------------------|---------------|
| apikey | Your OpenAlgo API key | Mandatory | - |
| symbol | Option symbol, for example `NIFTY06OCT2622400CE` | Mandatory | - |
| exchange | `NFO`, `BFO`, `MCX`, `CDS`, `NCO`, `BCD`, `NCDEX` or `CRYPTO` | Mandatory | - |
| interest_rate | Annual risk-free rate in percent, 0 to 100 | Optional | 0 |
| forward_price | Price to use as the forward, skipping the lookup below | Optional | - |
| underlying_symbol | Symbol to quote for the underlying price | Optional | From the option symbol |
| underlying_exchange | Exchange of `underlying_symbol` | Optional | See below |
| expiry_time | Expiry time `HH:MM` (IST) instead of the exchange's cut-off | Optional | Exchange cut-off |

## Response Fields

| Field | Type | Description |
|-------|------|-------------|
| status | string | "success" or "error" |
| symbol | string | Option symbol |
| exchange | string | Exchange |
| underlying | string | Underlying read from the symbol |
| strike | number | Strike price |
| option_type | string | `CE` or `PE` |
| expiry_date | string | Expiry, `DD-Mon-YYYY` |
| days_to_expiry | number | Days left to the expiry cut-off, with fractions; 0 once it has passed |
| spot_price | number | The forward the option was priced against (see below) |
| option_price | number | The option's last price |
| interest_rate | number | The rate used; `0` when none was sent |
| implied_volatility | number or null | Implied volatility in percent; null once the expiry cut-off has passed, and null when it is not reported (see below) |
| greeks | object | The Greeks; past the cut-off, the settled values described below; when the IV is not reported, those of a leg worth its intrinsic value |
| note | string | Present when the answer is not a solved one, and says why |

### Greeks Object Fields

| Field | Type | Description |
|-------|------|-------------|
| delta | number | Change in option price for a 1 point move of the underlying |
| gamma | number | Change in delta for a 1 point move of the underlying |
| theta | number | Change in option price per calendar day (negative for a buyer) |
| vega | number | Change in option price for a 1% change in volatility |
| rho | number | Change in option price for a 1% change in the interest rate |

### When there is no time value

An option priced at or below its intrinsic value (deep in the money) cannot
have an implied volatility. The answer is still a success, with
`implied_volatility: 0`, a delta of `1` (call) or `-1` (put), the other Greeks
`0`, and three more fields:

| Field | Description |
|-------|-------------|
| intrinsic_value | The option's intrinsic value |
| time_value | Price minus intrinsic value, never below 0 |
| note | `Deep ITM option with no time value - theoretical Greeks returned`, or `IV calculation not possible - theoretical deep ITM Greeks returned` |

### When the IV is not reported

- **An IV above 500 percent with under a day to expiry is not reported.** It
  prices a move inside hours or seconds that no listed underlying is priced
  for, so the price behind it is a last trade from earlier. The answer is a
  success with `implied_volatility` null, `intrinsic_value`, `time_value`, a
  `note`, and the Greeks of a leg worth its intrinsic value: `delta` 1 (call)
  or -1 (put) in the money and 0 out of it, `gamma`, `theta`, `vega` and `rho`
  0. With a day or more left the IV is reported however high it is: a price
  that needs 600 percent two days out reads 600, not 500.
- **A price no volatility can give**, a call at or above the forward or a put
  at or above the strike, is answered the same way, with a `note` that says so.

### From the cut-off to the close of that day's session

The answer is still a success, with `days_to_expiry` 0, `intrinsic_value`,
`time_value` 0 and `implied_volatility` null, because the settlement price is
fixed. `gamma`, `theta`, `vega` and `rho` are 0. `delta` is what the leg has
become: 1 (call) or -1 (put) for an in-the-money leg settled by delivery (a
stock option on NFO or BFO, an option on an MCX future), and 0 for an
out-of-the-money leg and for every cash-settled contract (index, currency,
crypto, MCX index options). In or out of the money is judged against
`spot_price`, the price this answer used, not the exchange's settlement price:
for a strike close to it, check the settlement price. The `note` says this for
the leg at hand. After the session has closed the contract has expired: HTTP
400, `Option has expired on DD-Mon-YYYY`.

## How the price is worked out

- The model is Black-76, priced against a forward.
- **The forward.** With `forward_price`, that number. Otherwise, when
  `underlying_symbol` is not sent or is the option's own underlying, the
  synthetic future of the same expiry (ATM strike + call - put, as in
  [SyntheticFuture](./syntheticfuture.md)); if that cannot be worked out, the
  underlying's LTP. With another `underlying_symbol` (a future, for example),
  that symbol's LTP. `spot_price` in the answer is the forward used.
- **The underlying's exchange**, when not sent: `NSE_INDEX` for NIFTY,
  BANKNIFTY, FINNIFTY, MIDCPNIFTY, NIFTYNXT50, NIFTYIT, NIFTYPHARMA and
  NIFTYBANK;
  `BSE_INDEX` for SENSEX, BANKEX and SENSEX50; `CDS` for currency pairs and on
  CDS; `MCX` for commodities and on MCX; `CRYPTO` on CRYPTO; otherwise `NSE`.
- **Time to expiry** is the real time left to the exchange's cut-off on the
  expiry day, unless you send `expiry_time`: ten minutes before it the Greeks
  are priced with ten minutes. The cut-off is 15:30 IST for NFO, BFO and most
  exchanges (when the settlement price of an expiring contract is fixed; a
  stock option trades on to 15:45 with no time value left), 12:30 for CDS, the
  close of that day's session in the market calendar for MCX and NCO (23:55
  as shipped), 17:30 for CRYPTO and 21:30 for XAUT options.
- **MCX** closes at 23:30 while the US is on daylight saving time (mid March
  to early November), and the calendar does not change with it: in those
  months set the MCX close to 23:30 under Admin, Market Timings, or the Greeks
  count 25 minutes that are not there and implied volatility reads low.

## Errors

| HTTP | Body | Cause and fix |
|------|------|---------------|
| 400 | `{"status": "error", "message": "Validation failed", "errors": {"exchange": ["Must be one of: NFO, BFO, MCX, CDS, NCO, BCD, NCDEX, CRYPTO."]}}` | A field is missing or not valid. Field errors are under `errors`. |
| 400 | `Failed to fetch option price: Symbol 'NIFTY01JAN2010000CE' not found for exchange 'NFO'. ...` | The option is not in the master contract. |
| 400 | `Option has expired on 06-Oct-2026` | The session the option expired in has closed. |
| 401 | `Invalid openalgo apikey` | The key is wrong, or no broker is logged in. This endpoint answers 401, not 403, as on OpenAlgo web. |
| 404 | `Option LTP not available` | The option's last price is 0. |
| 404 | `Underlying LTP not available` | The underlying's last price is 0. |
| 400 or 500 | `Failed to fetch underlying price: <reason>` | The underlying's quote failed; check `underlying_symbol` and `underlying_exchange`. |
| 500 | `Failed to calculate Implied Volatility: <reason>` | The volatility could not be solved for a reason other than missing time value. |
| 500 | `Failed to get option Greeks: Failed to parse option symbol ...` | The symbol is not an option symbol (`<UNDERLYING><DDMMMYY><STRIKE><CE/PE>`). |
| 500 | `Failed to get option Greeks: Invalid expiry_time format: ...` | `expiry_time` is not `HH:MM`. |

## Notes

- Prices come from your broker, also in analyzer mode.
- Underlyings with digits, `&` or `-` in their name (`M&M`, `BAJAJ-AUTO`,
  `360ONE`) are read correctly from the option symbol.
- For many options at once use [MultiOptionGreeks](./multioptiongreeks.md); for
  a whole chain use [OptionChain](./optionchain.md) with `with_greeks`.

## Use Cases

- **Position sizing**: delta as a hedge ratio
- **Risk management**: watch gamma
- **Time decay**: track theta
- **Volatility trading**: watch vega and implied volatility

---

**Back to**: [API Documentation](../README.md)
