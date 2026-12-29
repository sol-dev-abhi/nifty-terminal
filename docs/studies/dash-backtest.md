# DASH reads backtest

> About this file: a backtest on a limited number of past days, with rules partly chosen on the same days. Real results are usually worse. Educational only, not investment advice.

Made by `nifty-terminal dash-test` from replays/. Each read is taken at 11:00, 12:00 and 13:00 on every saved day; it is right when the index closes (15:29 candle) on the side it pointed to. The three times are pooled, so the samples overlap: treat ±5–7% as noise.

## NIFTY

| read | right | n |
|---|---:|---:|
| vs yesterday's mid (H+L)/2 | 62.4% ✓ | 189 |
| vs yesterday's close | 61.4% ✓ | 189 |
| vs today's open | 57.7% ✓ | 194 |
| half of today's range | 57.4% ✓ | 195 |
| future vs today's VWAP | 56.8% ✓ | 162 |
| first 30 min direction | 56.4% ✓ | 195 |
| EMA 20 vs 50 (1m) | 54.9% | 195 |
| EMA 9 vs 21 (5m) | 54.9% | 195 |
| RSI 14 vs 50 (5m) | 52.8% | 195 |
| Supertrend 10,3 (5m) | 50.8% | 195 |

Verdict (net vote of the ✓ reads):

| net agreeing | close went that way | n |
|---|---:|---:|
| 1+ | 61.7% | 180 |
| 2+ | 62.4% | 170 |
| 3+ | 62.7% | 150 |
| 4+ | 60.9% | 138 |
| 5+ | 61.6% | 99 |

## BANKNIFTY

| read | right | n |
|---|---:|---:|
| Supertrend 10,3 (5m) | 53.0% | 132 |
| vs yesterday's mid (H+L)/2 | 50.8% | 126 |
| EMA 9 vs 21 (5m) | 48.5% | 132 |
| vs today's open | 47.0% | 132 |
| EMA 20 vs 50 (1m) | 46.2% | 132 |
| RSI 14 vs 50 (5m) | 46.2% | 132 |
| future vs today's VWAP | 46.2% | 132 |
| vs yesterday's close | 46.0% | 126 |
| first 30 min direction | 45.5% | 132 |
| half of today's range | 43.2% | 132 |

Verdict (net vote of the ✓ reads):

| net agreeing | close went that way | n |
|---|---:|---:|

## SENSEX

| read | right | n |
|---|---:|---:|
| vs yesterday's mid (H+L)/2 | 60.3% ✓ | 126 |
| vs today's open | 55.3% ✓ | 132 |
| EMA 20 vs 50 (1m) | 53.8% | 132 |
| half of today's range | 53.8% | 132 |
| Supertrend 10,3 (5m) | 53.8% | 132 |
| vs yesterday's close | 53.2% | 126 |
| EMA 9 vs 21 (5m) | 53.0% | 132 |
| RSI 14 vs 50 (5m) | 53.0% | 132 |
| future vs today's VWAP | 53.0% | 132 |
| first 30 min direction | 49.2% | 132 |

Verdict (net vote of the ✓ reads):

| net agreeing | close went that way | n |
|---|---:|---:|
| 1+ | 58.9% | 112 |
| 2+ | 59.4% | 106 |

Educational only, not investment advice.
