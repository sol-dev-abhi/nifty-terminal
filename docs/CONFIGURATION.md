# Settings

Settings are lines in `.env` in your data folder (`nifty-terminal home` prints it). Restart the app after a change.
[`.env.example`](../.env.example) has them all with their defaults.

## Basics

| Setting | Default | |
|---|---|---|
| `KITE_API_KEY`, `KITE_API_SECRET` | | from [Kite setup](KITE_SETUP.md) |
| `INDEX` | `nifty` | or `banknifty`, `sensex` |
| `VIEW` | `full` | first screen |
| `PAPER_CAPITAL` | `2600000` | paper money, in rupees |

## Real orders

**Off until you add `TRADING=on`.** Demo and replay are always paper. Read this part before you switch it on.

| Setting | Live default | |
|---|---|---|
| `TRADING` | off | `on` allows real orders |
| `MAX_LOTS_PER_ORDER` | 20 | bigger new orders are refused |
| `DAILY_LOSS_LIMIT` | 10000 | after losing this much in a day, only exits and cancels work |
| `NO_AVERAGING_DOWN` | on | refuses adding to a losing position |
| `KITE_PRODUCT` | `NRML` | or `MIS` |
| `HEDGE_BUYS` | off | buys start as debit spreads |

- Every order needs a ticket, a review and `y`.
- A new order that needs more than your free funds is refused.
- Opening sells always buy the hedge first. A naked sell is refused.
- Exits and cancels are never blocked.
- An order without a reply says it *may* have been placed: check Kite before trying again. It is never sent twice by itself.
- The limits are helpers inside this app. They don't see or stop what you do in Kite itself. For a hard stop, use
  Zerodha's **Kill switch** in Console.
- API orders need a static IP registered with Zerodha ([why](KITE_SETUP.md#when-something-goes-wrong)).

## Autobot Optimus

It trades the app's own signals so you can study them in `demo` or `replay`. In live mode it refuses to start unless **both** `TRADING=on` and
`BOT_LIVE=on` are set, and exchange rules on automated orders are then your responsibility. We don't recommend it.

| Setting | Default | |
|---|---|---|
| `BOT_MIN_SCORE` | 60 | weakest signal it takes |
| `BOT_MAX_TRADES`, `BOT_LOSS_LIMIT` | 6, 60000 | stops for the day after either |
| `BOT_SIZING` | `dynamic` | lots from risk per trade; `fixed` uses `BOT_LOTS` (10) |
| `BOT_RISK_PER_TRADE`, `BOT_MIN_LOTS`, `BOT_MAX_LOTS` | 10000, 2, 20 | |
| `BOT_SELL_ONLY`, `BOT_HEDGE_STEPS` | 0, 4 | hedged credit spreads |

## Signals

| Setting | Default | |
|---|---|---|
| `SCORE_MODE` | `exp` | agreement counts extra; `linear` = simple adding |
| `CYCLE_LEN`, `CYCLE_ANCHOR` | 25, `2026-10-28 11:00` | time cycles |
| `CYCLE_SIGNAL` | 0 | 1 = cycle breaks also make signals |
| `IND_FACTORS` | 0 | 1 = EMA, RSI and Supertrend change scores (tested worse) |

## Your files

All in the data folder, all ignored by git:

| | |
|---|---|
| `.env`, `.kite_token` | keys and today's login. **Never share these** |
| `replays/`, `history/` | days you fetched |
| `recordings/`, `journal/`, `reviews/`, `snapshots/` | what the live app saw, your fills, reviews, restart state |
| `levels*.json`, `playbook*.json`, `style.json` | your levels, learned odds, trading-style report |
