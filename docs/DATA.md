# Data: where it comes from

| Mode | Source | Needs |
|---|---|---|
| `demo`, `tour` | made up on your computer: a random but NIFTY-like market | nothing |
| live | Zerodha Kite Connect, with your keys | [Kite setup](KITE_SETUP.md) |
| `replay` | days you saved with `fetch` | Kite once, then works offline |

## What Kite gives, and what it doesn't

- **Live:** index, future and every option near the money: price, volume, OI, 5 best bids and offers.
- **Past:** 1-minute index candles, 5-minute future and 15-minute option candles with OI, but only for contracts that haven't expired yet.
- For days whose options have expired, `fetch` keeps the real index and future, and replay **models** the option prices from that day's India VIX. The app says so.
- There is no history of the order book, so in a replay the book is made up.
- Limits: 3 history requests a second, 3 live connections per app. The app keeps inside them.

`fetch` early and often: today's real option data can only be saved while the contract is listed. After 15:31 today counts too.

## Free public sources

You can check the app's numbers against these, or use them for your own study. They have their own terms of use.

| Source | What |
|---|---|
| [NSE option chain](https://www.nseindia.com/option-chain) | NIFTY and BANKNIFTY chain with OI, refreshed every few minutes |
| [NSE derivatives reports](https://www.nseindia.com/all-reports-derivatives) | end-of-day files for every contract ("bhavcopy") |
| [BSE option chain](https://www.bseindia.com/markets/Derivatives/DeriReports/DeriOptionchain.html) | SENSEX |
| [Kite's instrument list](https://api.kite.trade/instruments/NFO) | every contract's symbol, strike, expiry and lot size (CSV, no login) |

**No market data is included in this repository.** Prices belong to the exchanges and Zerodha's terms don't allow passing them on. Please don't
add any in an issue or pull request.

## Plug in another source

Everything reaches the app as `Event`s on a channel (`src/main.rs`), so a new feed is one task that sends them. `run_demo` in `src/kite.rs` is
the smallest example. To load your own past days, write files in the replay format below, and `replay` plays them:

`replays/nifty-2026-12-18.json`

```json
{
  "date": "2026-12-18", "index": "NIFTY", "prev_close": 25660.25, "expiry": "2026-12-22", "lot": 65, "vix": 12.4,
  "spot": [[1797565500, 25700.0, 25712.5, 25690.1, 25705.3]],
  "fut": { "token": 1, "symbol": "NIFTY26DECFUT", "bars": [[1797565500, 25750.0, 25760.0, 25742.0, 25755.0, 120000, 14000000]] },
  "options": [{ "token": 2, "symbol": "NIFTY26D2225700CE", "strike": 25700.0, "is_call": true, "bars": [[1797565500, 110.0, 118.0, 104.0, 112.0, 900000, 5200000]] }]
}
```

Times are Unix seconds. `spot` is one row per minute: time, open, high, low, close. `bars` add volume and OI; the future's are 5 minutes, options' 15.
Leave `options` empty to have the chain modelled from `vix`. The numbers above are made up.
