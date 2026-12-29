# Holidays

Get the market holidays of a year, with the exchanges each holiday closes and
any session that still runs that day (for example MCX's evening session, or
Muhurat trading).

A valid API key is enough; no broker needs to be logged in.

## Endpoint URL

```http
POST http://127.0.0.1:5000/api/v1/market/holidays
```

## Sample API Request

```json
{
  "apikey": "<APIKEY>",
  "year": 2027
}
```

## Sample cURL Request

```bash
curl -X POST http://127.0.0.1:5000/api/v1/market/holidays \
  -H 'Content-Type: application/json' \
  -d '{
  "apikey": "<APIKEY>",
  "year": 2027
}'
```

## Sample API Response

Trimmed to three of the fifteen holidays of 2027. On 1 January MCX closes at
17:00 and nothing else closes, on 19 February only currency closes, and on
22 March MCX opens at 17:00.

```json
{
  "status": "success",
  "year": 2027,
  "timezone": "Asia/Kolkata",
  "data": [
    {
      "date": "2027-01-01",
      "description": "New Year Day",
      "holiday_type": "TRADING_HOLIDAY",
      "closed_exchanges": [],
      "open_exchanges": [
        {"exchange": "MCX", "start_time": 1798774200000, "end_time": 1798803000000},
        {"exchange": "NCO", "start_time": 1798774200000, "end_time": 1798803000000}
      ]
    },
    {
      "date": "2027-02-19",
      "description": "Chhatrapati Shivaji Maharaj Jayanti",
      "holiday_type": "TRADING_HOLIDAY",
      "closed_exchanges": ["CDS", "BCD"],
      "open_exchanges": []
    },
    {
      "date": "2027-03-22",
      "description": "Holi",
      "holiday_type": "TRADING_HOLIDAY",
      "closed_exchanges": ["NSE", "BSE", "NFO", "BFO", "CDS", "BCD"],
      "open_exchanges": [
        {"exchange": "MCX", "start_time": 1805715000000, "end_time": 1805739900000},
        {"exchange": "NCO", "start_time": 1805715000000, "end_time": 1805739900000}
      ]
    }
  ]
}
```

## Request Body

| Parameter | Description | Mandatory/Optional | Default Value |
|-----------|-------------|-------------------|---------------|
| apikey | Your OpenAlgo API key | Mandatory | - |
| year | Year, 2020 to 2050 | Optional | The current year (IST) |

## Response Fields

| Field | Type | Description |
|-------|------|-------------|
| status | string | "success" or "error" |
| year | number | The year listed |
| timezone | string | Always `Asia/Kolkata` |
| data | array | Holidays in date order |

### Holiday Object Fields

| Field | Type | Description |
|-------|------|-------------|
| date | string | The day, `YYYY-MM-DD` |
| description | string | The holiday's name |
| holiday_type | string | See below |
| closed_exchanges | array | Exchanges closed all day |
| open_exchanges | array | Sessions that run that day |

### Open Exchanges Object Fields

| Field | Type | Description |
|-------|------|-------------|
| exchange | string | Exchange code |
| start_time | number | Session start, epoch **milliseconds** |
| end_time | number | Session end, epoch **milliseconds** |

## Holiday Types

| Type | Description |
|------|-------------|
| TRADING_HOLIDAY | The exchanges in `closed_exchanges` are closed. When NSE is not one of them, an exchange named in neither list keeps its usual hours |
| SETTLEMENT_HOLIDAY | No settlement; trading may still run |
| SPECIAL_SESSION | A special session on a non-trading day, such as Muhurat trading |

## Errors

| HTTP | message | Cause and fix |
|------|---------|---------------|
| 400 | `{"year": ["Must be greater than or equal to 2020 and less than or equal to 2050."]}` | Year outside 2020 to 2050. |
| 400 | `{"year": ["Not a valid integer."]}` | `year` is not a whole number. |
| 400 | `{"<field>": ["Unknown field."]}` | A field other than `apikey` and `year`. |
| 403 | `Invalid openalgo apikey` | The key is wrong. |
| 500 | `An unexpected error occurred` | The calendar could not be read. |

## Notes

- The desktop ships the 2025, 2026 and 2027 holiday lists of OpenAlgo web. A
  year with nothing listed answers a success with an empty `data`. You can add
  and remove holidays on **Admin > Market Holidays**; this endpoint answers
  from that list.
- The holidays of 2027 are added once, when a version of the app that has them
  first starts. A holiday you had entered for one of those dates stays as it
  is, and one you delete later stays deleted.
- Diwali, 29 October 2027, is listed as closed until the exchanges announce the
  Muhurat session, which they do shortly before it.
- A holiday on a Saturday or Sunday is not listed, because nothing trades then.
- In the desktop the API key is checked: a wrong key gets 403. OpenAlgo web
  answers this endpoint without checking the key, so a client that works there
  with its real key works here unchanged.
- Times are epoch milliseconds, unlike [History](../market-data/history.md),
  which uses seconds.

## Use Cases

- **Calendar planning**: know trading days in advance
- **Strategy scheduling**: skip or adjust strategies on holidays
- **Risk management**: plan for thin-liquidity days

## Related

- [Timings](./timings.md) - the trading sessions of one date

---

**Back to**: [API Documentation](../README.md)
