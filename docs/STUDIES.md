# Studies

The hit rates on the screens come from these backtests. Read them with care:

- **Few days.** Most used 60 to 66 saved days (September to December 2026); the opening-range study used a year of 5-minute candles.
- **Same days for choosing and testing** in many cases, which makes results look better than they will be.
- **Points, not money.** Spread, charges, slippage and time decay eat much of a small edge, more so on weekly options.
- Old option prices were partly modelled, because Kite removes expired contracts.

| Study | In one line | Rerun |
|---|---|---|
| [Simple reads (DASH)](studies/dash-backtest.md) | yesterday's middle and close did best, about 6 in 10; RSI and Supertrend were a coin flip | `dash-test` |
| [VWAP](studies/vwap-backtest.md) | which side of VWAP matters more than buying the pullback; options far above their own VWAP did worse | `vwap-test` |
| [Breakouts](studies/breakout-backtest.md) | most first breaks come back; a retest or two 15-minute closes helped | `breakout-test` |
| [Opening range, 1 year](studies/orb-backtest.md) · [saved days](studies/orb-saved-days.md) | entering on the break made almost nothing before costs; waiting for a retest did better | `orb-test` |
| [Volume profile](studies/profile-backtest.md) | yesterday's levels held about as often as random prices | `profile-test` |
| [Sessions](studies/session-backtest.md) | Asia hours against London hours | `session-test` |
| [Time cycles](studies/cycle-backtest.md) · [every length](studies/cycle-sweep.md) | breaking the last day-long block's range mattered, the exact count didn't | `cycle-test` |
| [Gann Square of 9](studies/gann-test.md) | no better than random levels | |
| [Indicators](studies/indicator-backtest-nifty.md) | small edges of 53 to 54%; fading RSI 70 / 30 lost | |
| [GLANCE direction](studies/glance-backtest-nifty.md) | what followed each label | |
| [OI zones](studies/zone-validation-nifty.md) | how often zones held | |

## Rerun them on your own days

```bash
nifty-terminal login
nifty-terminal fetch 60
nifty-terminal dash-test        # writes reports/, which the screens then use instead of the built-in numbers
```

`banknifty` and `sensex` days count too if you fetched them.

## Study your own trading

| Command | |
|---|---|
| `nifty-terminal review` | after the session: what the levels and signals did, and your trades (`review demo` for paper) |
| `nifty-terminal learn kite 30` | how price behaved at levels, used by `w` |
| `nifty-terminal style` | reads the tradebook or P&L file you downloaded from [Console](https://console.zerodha.com): time of day, holding time, size, habits |
| `nifty-terminal backtest kite 30` | the signals over past days |

Everything stays on your computer.

Educational only, not investment advice.
