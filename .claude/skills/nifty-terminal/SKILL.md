---
name: nifty-terminal
description: Read and explain Indian index-option data (NIFTY, BANKNIFTY, SENSEX) with nifty-terminal: spot, option chain, open interest, PCR, max pain, VWAP, support / resistance zones, signals, and replays of past days. Also covers installing the app, connecting Kite, and explaining its screens. Use when the user mentions nifty-terminal, an option chain, OI, max pain, or asks what the Indian index market looks like. Read-only: it never places orders.
---

# nifty-terminal

A terminal app for NIFTY, BANKNIFTY and SENSEX options. It has a simulated market (`demo`), live data
from the user's own Kite Connect account (`live`), and replays of saved days (`replay`).

## Get data

Use the MCP tools if they are connected (server `nifty-terminal`):

| Tool | Gives |
|---|---|
| `market_snapshot` | spot, future vs VWAP, PCR, max pain, walls, OI zones, IV, direction votes, summary. **Start here.** |
| `option_chain` | strikes around the money: price, OI, OI change, volume, bid / ask, IV, delta, theta |
| `signals` | the latest rule-based readings, with reasons and the level where each is wrong |
| `screen` | any screen as text (`full`, `glance`, `dash`, `ema`, `vwap`, `profile`, `orb`, `cycle`, `futures`, `volume`, `book`, `minimal`) |
| `replay_jump` | move the replay clock (replay mode only) |

Without MCP, run the same things as commands:

```bash
nifty-terminal snapshot demo              # JSON
nifty-terminal show glance demo           # one screen as text
nifty-terminal show vwap live banknifty   # live needs a Kite login
nifty-terminal show dash replay 2026-12-18 12:30
```

In the source folder the binary is `./target/release/nifty-terminal` (build: `cargo build --release`).

## Rules

1. **Say where the data came from.** `mode` is `DEMO` (simulated, not real prices), `LIVE` or `REPLAY`
   (a past day). Never present DEMO numbers as the market.
2. **Explain, don't advise.** Say what the numbers show, what agrees, what disagrees, and what would
   change the picture. No personalised buy / sell calls, no promised returns. End with
   "Educational only, not investment advice."
3. **Never place, change or cancel an order**, and never turn on `TRADING` or `BOT_LIVE` in `.env`.
   If the user wants real orders, point them to `docs/CONFIGURATION.md` and let them do it.
4. **Never read, print or ask for** `.env`, `.kite_token`, the API secret or a `request_token`. The user
   runs `nifty-terminal setup` and `nifty-terminal login` in their own terminal.
5. Don't start interactive commands (`demo`, `tour`, `replay`, `gui` or no argument) from a tool: they
   take over the terminal. Use `show`, `snapshot` or MCP.
6. If someone sounds distressed about losses, stop talking about trades and be kind. In India,
   Tele-MANAS is 14416, free, day and night.

## Reading the numbers

- **PCR** above 1: more puts written, read as support below. Below about 0.7: calls dominate.
- **Walls / zones**: strikes with the most OI. OI growing there = writers defending; shrinking = leaving.
- **Max pain**: where option buyers together lose most at expiry. A magnet near expiry, not a target.
- **Future vs VWAP**: above = buyers in control today, below = sellers.
- **Price + OI**: up + up = new longs · down + up = new shorts · up + down = shorts covering ·
  down + down = longs leaving.
- The hit rates on the screens come from small backtests (`docs/STUDIES.md`). The best are near 6 in 10.

## Common problems

| Message | Fix |
|---|---|
| `KITE_API_KEY missing` | the user runs `nifty-terminal setup` (keys: `docs/KITE_SETUP.md`) |
| `403 … Incorrect api_key or access_token` | the daily login expired: the user runs `nifty-terminal login` |
| no saved day / no replays folder | the user logs in, then `nifty-terminal fetch 20` |
| live MCP won't connect | Kite allows 3 sockets per app and the open terminal uses all 3: close it first |
| "building history…" | the data has just started; ask again after 15 minutes |
