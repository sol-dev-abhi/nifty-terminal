# Indicator backtest · NIFTY 1-minute candles · 61 days (2026-09-15 → 2026-12-11)

> About this file: a backtest on a limited number of past days, with rules partly chosen on the same days. Real results are usually worse. Educational only, not investment advice.

Every minute 09:30 → 14:59: each indicator on each timeframe (completed candles only, warmed up
with the previous days). When it points up (+1) or down (−1): did NIFTY then move that way?
avg = average move in the indicator's direction over the next 5 / 15 / 30 min (index pts; random ≈ 0).
hit = share of times the 15-min move went its way. Typical |move| for comparison: 12.6 / 21.9 / 31.2 pts.

| indicator | tf | n | hit 15m | avg 5m | avg 15m | avg 30m |
|---|---|---:|---:|---:|---:|---:|
| EMA 9/21 | 1m | 19810 | 52.5% | +0.55 | +1.93 | +2.80 |
| EMA 9/21 | 3m | 19750 | 51.8% | +0.49 | +0.75 | +1.25 |
| EMA 9/21 | 5m | 19690 | 52.2% | +0.14 | +0.56 | +1.00 |
| EMA 9/21 | 15m | 17670 | 53.8% | +0.47 | +1.64 | +3.42 |
| EMA 9/21 fresh cross | 1m | 2271 | 50.4% | -0.34 | +0.26 | +0.48 |
| EMA 9/21 fresh cross | 3m | 1860 | 54.0% | +2.39 | +2.62 | +3.39 |
| EMA 9/21 fresh cross | 5m | 2060 | 49.4% | -0.21 | +0.37 | +1.56 |
| EMA 9/21 fresh cross | 15m | 1575 | 53.1% | -0.41 | +0.62 | +3.39 |
| RSI 55/45 momentum | 1m | 13781 | 52.3% | +0.59 | +2.05 | +3.21 |
| RSI 55/45 momentum | 3m | 14527 | 53.1% | +0.64 | +1.63 | +2.31 |
| RSI 55/45 momentum | 5m | 14820 | 53.4% | +0.50 | +1.48 | +1.98 |
| RSI 55/45 momentum | 15m | 15130 | 53.3% | +0.45 | +1.13 | +1.71 |
| RSI 70/30 reversal | 1m | 2010 | 48.5% | -0.95 | -2.43 | -3.79 |
| RSI 70/30 reversal | 3m | 2805 | 46.3% | -1.40 | -3.08 | -4.68 |
| RSI 70/30 reversal | 5m | 3480 | 46.1% | -0.97 | -2.63 | -4.30 |
| RSI 70/30 reversal | 15m | 4135 | 44.0% | -1.14 | -2.95 | -4.53 |
| MACD histogram | 1m | 19805 | 50.5% | +0.25 | +0.66 | +1.42 |
| MACD histogram | 3m | 19735 | 50.2% | +0.24 | +1.07 | +1.30 |
| MACD histogram | 5m | 19665 | 49.3% | +0.20 | -0.03 | -0.30 |
| MACD histogram | 15m | 13245 | 52.5% | +0.37 | +0.92 | +1.42 |
| MACD hist turning | 1m | 9373 | 48.8% | -0.37 | -0.71 | -1.29 |
| MACD hist turning | 3m | 9700 | 50.3% | -0.08 | -0.59 | -0.43 |
| MACD hist turning | 5m | 9825 | 52.1% | +0.09 | +1.08 | +2.06 |
| MACD hist turning | 15m | 7350 | 45.5% | -0.34 | -0.99 | -1.98 |
| Supertrend 10,3 | 1m | 19825 | 51.2% | +0.49 | +1.50 | +1.88 |
| Supertrend 10,3 | 3m | 19804 | 52.6% | +0.25 | +0.70 | +1.27 |
| Supertrend 10,3 | 5m | 19780 | 53.3% | +0.46 | +1.34 | +2.33 |
| Supertrend 10,3 | 15m | 19660 | 53.7% | +0.51 | +1.47 | +2.36 |

## Best timeframe per indicator (by average 15-min move in its direction, n ≥ 300)

| indicator | best tf | avg 15m | hit 15m | n |
|---|---|---:|---:|---:|
| EMA 9/21 | 1m | +1.93 | 52.5% | 19810 |
| EMA 9/21 fresh cross | 3m | +2.62 | 54.0% | 1860 |
| RSI 55/45 momentum | 1m | +2.05 | 52.3% | 13781 |
| RSI 70/30 reversal | 1m | -2.43 | 48.5% | 2010 |
| MACD histogram | 3m | +1.07 | 50.2% | 19735 |
| MACD hist turning | 5m | +1.08 | 52.1% | 9825 |
| Supertrend 10,3 | 1m | +1.50 | 51.2% | 19825 |

Real NIFTY index candles (not modelled). No costs. Educational only, not investment advice.
